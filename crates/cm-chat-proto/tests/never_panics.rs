//! Arbitrary JSON never panics a parser, from either side.

use cm_chat_proto::desktop::{ChatAppRequest, ChatDesktop, ChatDesktopCommand};
use cm_chat_proto::{
    AddChatImage, ChatCommand, ChatCommandResult, ChatEvent, ChatEventBatch, ChatHello,
    ChatHelloReply, ChatItem, ChatItemsQuery, ChatListPage, ChatListQuery, ChatOpened,
    ChatSnapshot, MarkChatSeen, OpenChat, StartChat, limits, parse_request,
};
use proptest::prelude::*;
use serde_json::{Map, Value};

fn json_value() -> impl Strategy<Value = Value> {
    let words = prop_oneof![
        Just("kind".to_owned()),
        Just("state".to_owned()),
        Just("body".to_owned()),
        Just("action".to_owned()),
        Just("answer".to_owned()),
        Just("chat".to_owned()),
        Just("seq".to_owned()),
        "[a-zA-Z]{0,8}",
    ];
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        prop_oneof![
            Just("itemAdded".to_owned()),
            Just("card".to_owned()),
            Just("send".to_owned()),
            Just("permission".to_owned()),
            Just("2026-11-21T08:00:00Z".to_owned()),
            Just("33333333-2222-4333-8444-555555555555".to_owned()),
            any::<String>(),
        ]
        .prop_map(Value::String),
    ];
    leaf.prop_recursive(5, 64, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::vec((words.clone(), inner), 0..6)
                .prop_map(|fields| Value::Object(fields.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

fn read_all(value: &Value) {
    let text = value.to_string();
    let _ = serde_json::from_str::<ChatEvent>(&text);
    let _ = serde_json::from_str::<ChatEventBatch>(&text);
    let _ = serde_json::from_str::<ChatItem>(&text);
    let _ = serde_json::from_str::<ChatSnapshot>(&text);
    let _ = serde_json::from_str::<ChatOpened>(&text);
    let _ = serde_json::from_str::<ChatListPage>(&text);
    let _ = serde_json::from_str::<ChatHelloReply>(&text);
    let _ = serde_json::from_str::<ChatCommandResult>(&text);
    let _ = serde_json::from_str::<ChatDesktop>(&text);
    let _ = serde_json::from_str::<ChatAppRequest>(&text);
    let _ = parse_request::<ChatCommand>(&text);
    let _ = parse_request::<StartChat>(&text);
    let _ = parse_request::<AddChatImage>(&text);
    let _ = parse_request::<OpenChat>(&text);
    let _ = parse_request::<ChatListQuery>(&text);
    let _ = parse_request::<ChatItemsQuery>(&text);
    let _ = parse_request::<ChatHello>(&text);
    let _ = parse_request::<MarkChatSeen>(&text);
    let _ = parse_request::<ChatDesktopCommand>(&text);
    let _ = limits::bound_tool_input(value);
}

proptest! {
    #[test]
    fn arbitrary_json_never_panics_a_parser(value in json_value()) {
        read_all(&value);
    }

    #[test]
    fn arbitrary_text_never_panics_a_request_parser(text in any::<String>()) {
        let _ = parse_request::<ChatCommand>(&text);
        let _ = serde_json::from_str::<ChatEvent>(&text);
    }

    #[test]
    fn cuts_never_split_a_character(text in any::<String>(), max in 0usize..64) {
        let start = limits::cut_bytes(&text, max);
        prop_assert!(start.len() <= max && text.starts_with(start));
        let bounded = limits::head_and_tail(&text, max + 8);
        prop_assert!(bounded.text.len() <= max + 8 || bounded.total.is_none());
        let pieces = limits::split_text(&text, max);
        prop_assert_eq!(pieces.concat(), text);
    }
}
