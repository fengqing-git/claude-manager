use std::time::Duration;

use cm_chat_proto::{
    Capability, ChatHello, ChatHelloReply, ChatImageQuery, ChatListQuery, ChatOpened, OpenChat,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::*;
use crate::api::capability::PhoneCapability;
use crate::api::computer::{ComputerInfo, ComputerPlatform, GetComputer};
use crate::api::conversation::ChatWatch;
use crate::api::event::{SESSION_STREAM, Watching};
use crate::channel::{Request, SubscriptionId};

type Client = PhoneClient<&'static str>;

fn chat() -> ChatRef {
    serde_json::from_value(json!({
        "instance": "0194e3a0-0000-7000-8000-000000000001",
        "session": "33333333-2222-4333-8444-555555555555",
    }))
    .unwrap()
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn info(methods: &[Method]) -> ComputerInfo {
    ComputerInfo {
        name: "Studio".to_owned(),
        platform: ComputerPlatform::Mac,
        app_version: "0.1.41".to_owned(),
        chat: ChatHelloReply {
            protocol: 1,
            min_protocol: 1,
            capabilities: Capability::V1.to_vec(),
            viewer: None,
        },
        methods: methods
            .iter()
            .map(|method| method.name().to_owned())
            .collect(),
        capabilities: PhoneCapabilities::default(),
        accounts: Vec::new(),
        features: Vec::new(),
    }
}

fn answer(client: &mut Client, id: RequestId, response: ApiResponse) -> Reply<&'static str> {
    let response = Response {
        id,
        result: Ok(response.encode().unwrap()),
    };
    client.on_response(response).unwrap()
}

fn described(methods: &[Method]) -> Client {
    let mut client = Client::new();
    let hello = GetComputer {
        chat: ChatHello {
            protocol: 1,
            capabilities: Vec::new(),
        },
        features: Vec::new(),
    };
    let (id, _) = client.call(hello, deadline(), "hello").unwrap();
    answer(&mut client, id, ApiResponse::GetComputer(info(methods)));
    client
}

fn event(subscription: u64, sequence: u64, body: Value) -> Event {
    Event {
        subscription: SubscriptionId(subscription),
        sequence,
        body: Zeroizing::new(body.to_string().into_bytes()),
    }
}

fn batch(next: u64, events: usize) -> Value {
    let events: Vec<Value> = (0..events)
        .map(|index| {
            json!({ "seq": next - 1 - index as u64, "at": "2026-11-21T08:00:00Z",
                    "body": { "kind": "textAppended", "id": "a", "text": "x" } })
        })
        .collect();
    json!({ "chat": chat(), "epoch": "e1", "next": next, "events": events })
}

fn resync_request(delivery: Delivery) -> Request {
    match delivery {
        Delivery::Resync(Message::Request(request)) => request,
        other => panic!("expected a resync, got {other:?}"),
    }
}

fn opened_chat(client: &mut Client) {
    let open = OpenChat {
        chat: chat(),
        epoch: None,
        after: None,
    };
    let (id, _) = client.call(open, deadline(), "open").unwrap();
    let snapshot: ChatOpened = serde_json::from_value(json!({
        "kind": "snapshot", "chat": chat(), "epoch": "e1", "next": 4, "title": "t", "cwd": "~",
        "status": { "state": "idle" },
    }))
    .unwrap();
    let watch = ChatWatch {
        subscription: 2,
        sequence: 1,
        opened: snapshot,
    };
    answer(client, id, ApiResponse::OpenChat(watch));
}

#[test]
fn asks_for_the_description_before_anything_else_and_only_what_it_lists() {
    let mut client = Client::new();
    let list = ChatListQuery::default();
    assert!(matches!(
        client.call(list.clone(), deadline(), "list"),
        Err(ClientError::NotDescribed)
    ));
    let mut client = described(&[Method::GetComputer, Method::ListChats]);
    assert!(client.call(list, deadline(), "list").is_ok());
    let image: ChatImageQuery =
        serde_json::from_value(json!({ "chat": chat(), "image": "img" })).unwrap();
    assert!(matches!(
        client.call(image, deadline(), "image"),
        Err(ClientError::NotServed(Method::ChatImage))
    ));
    assert!(client.serves(Method::ListChats) && !client.serves(Method::ChatImage));
    assert_eq!(client.capabilities(), Some(&PhoneCapabilities::default()));
}

#[test]
fn a_gap_in_the_computers_stream_watches_it_again() {
    let mut client = described(Method::ALL);
    let (id, _) = client.call(WatchComputer {}, deadline(), "watch").unwrap();
    let watching = Watching {
        subscription: 1,
        sequence: 1,
    };
    answer(&mut client, id, ApiResponse::WatchComputer(watching));
    let recent = json!({ "kind": "recentChanged" });
    assert!(matches!(
        client.on_event(&event(1, 1, recent.clone()), deadline()),
        Delivery::Computer(ComputerEvent::RecentChanged)
    ));
    let request = resync_request(client.on_event(&event(1, 3, recent.clone()), deadline()));
    assert_eq!(request.method, "computer.watch");
    assert!(matches!(
        client.on_event(&event(1, 4, recent.clone()), deadline()),
        Delivery::Dropped
    ));
    let again = Watching {
        subscription: 1,
        sequence: 5,
    };
    let reply = answer(&mut client, request.id, ApiResponse::WatchComputer(again));
    assert!(matches!(
        reply,
        Reply::Resynced(Ok(ApiResponse::WatchComputer(_)))
    ));
    assert!(matches!(
        client.on_event(&event(1, 5, recent), deadline()),
        Delivery::Computer(_)
    ));
}

#[test]
fn a_gap_in_a_conversation_opens_it_again_after_the_last_seq_applied() {
    let mut client = described(Method::ALL);
    opened_chat(&mut client);
    assert!(matches!(
        client.on_event(&event(2, 1, batch(6, 2)), deadline()),
        Delivery::Chat(_)
    ));
    let request = resync_request(client.on_event(&event(2, 3, batch(8, 1)), deadline()));
    assert_eq!(request.method, "chat.open");
    let reopen: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(reopen, json!({ "chat": chat(), "epoch": "e1", "after": 5 }));
    let watch = ChatWatch {
        subscription: 2,
        sequence: 4,
        opened: ChatOpened::Events {
            events: Vec::new(),
            next: 8,
            has_later: false,
        },
    };
    assert!(matches!(
        answer(&mut client, request.id, ApiResponse::OpenChat(watch)),
        Reply::Resynced(Ok(_))
    ));
    assert!(matches!(
        client.on_event(&event(2, 4, batch(9, 1)), deadline()),
        Delivery::Chat(_)
    ));
}

#[test]
fn a_batch_sent_empty_or_unreadable_is_fetched_again() {
    let mut client = described(Method::ALL);
    opened_chat(&mut client);
    let request = resync_request(client.on_event(&event(2, 1, batch(40, 0)), deadline()));
    let reopen: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(reopen["after"], json!(3));
    // While the computer lags, batch after batch goes out empty: one resync is enough.
    for sequence in 2..5 {
        assert!(matches!(
            client.on_event(&event(2, sequence, batch(40 + sequence, 0)), deadline()),
            Delivery::Dropped
        ));
    }
    assert!(client.next_deadline().is_some());
    let mut client = described(Method::ALL);
    opened_chat(&mut client);
    let unreadable = json!({ "chat": chat(), "epoch": 7 });
    assert_eq!(
        resync_request(client.on_event(&event(2, 1, unreadable), deadline())).method,
        "chat.open"
    );
}

#[test]
fn the_session_stream_needs_no_resync_and_carries_new_switches() {
    let mut client = described(Method::ALL);
    let changed = json!({ "kind": "capabilitiesChanged", "capabilities": ["view"] });
    assert!(matches!(
        client.on_event(&event(SESSION_STREAM.0, 3, changed), deadline()),
        Delivery::Session(SessionEvent::CapabilitiesChanged { .. })
    ));
    assert_eq!(
        client.capabilities(),
        Some(&PhoneCapabilities::of(&[PhoneCapability::View]))
    );
    let parting = json!({ "kind": "parting", "reason": "hibernating" });
    assert!(matches!(
        client.on_event(&event(SESSION_STREAM.0, 4, parting), deadline()),
        Delivery::Session(SessionEvent::Parting { .. })
    ));
    assert!(matches!(
        client.on_event(&event(9, 1, json!({})), deadline()),
        Delivery::Dropped
    ));
}

#[test]
fn a_refusal_comes_back_typed_and_a_new_session_starts_clean() {
    let mut client = described(Method::ALL);
    let (id, _) = client
        .call(ChatListQuery::default(), deadline(), "list")
        .unwrap();
    let refusal = ApiError::NotAllowed {
        capability: PhoneCapability::View,
    };
    let reply = client
        .on_response(Response {
            id,
            result: Err(refusal.to_remote()),
        })
        .unwrap();
    let Reply::Answer {
        context,
        result: Err(CallError::Refused(error)),
    } = reply
    else {
        panic!("expected the refusal");
    };
    assert_eq!((context, error), ("list", refusal));
    let (pending, _) = client
        .call(ChatListQuery::default(), deadline(), "pending")
        .unwrap();
    assert_eq!(client.new_session(), [(pending, "pending")]);
    assert!(matches!(
        client.call(ChatListQuery::default(), deadline(), "list"),
        Err(ClientError::NotDescribed)
    ));
}
