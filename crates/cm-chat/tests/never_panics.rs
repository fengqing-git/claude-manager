//! Nothing from Linux panics the wire: arbitrary lines, JSON and bytes.

use cm_chat::translate;
use cm_chat::wire::{BridgeMessage, LineSplitter, parse_line};
use cm_chat_proto::CardAnswer;
use proptest::prelude::*;
use serde_json::{Map, Value};

fn json_value() -> impl Strategy<Value = Value> {
    let words = prop_oneof![
        Just("type".to_owned()),
        Just("kind".to_owned()),
        Just("event".to_owned()),
        Just("id".to_owned()),
        Just("requestId".to_owned()),
        Just("input".to_owned()),
        Just("detail".to_owned()),
        Just("text".to_owned()),
        "[a-zA-Z]{0,8}",
    ];
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        prop_oneof![
            Just("event".to_owned()),
            Just("permission".to_owned()),
            Just("tool_end".to_owned()),
            Just("patch".to_owned()),
            Just("history_chunk".to_owned()),
            Just("repo_info".to_owned()),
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

fn translate_all(message: &BridgeMessage) {
    let _ = translate::ending_of(message);
    match message {
        BridgeMessage::Permission(request) => {
            if let Some(card) = translate::pending_card(request) {
                let _ = translate::need_of(&card.ask);
            }
            let _ = translate::bridge_answer(request, &CardAnswer::Terminal);
        }
        BridgeMessage::Event { event } => {
            let _ = translate::started_call(event);
            let _ = translate::ended_call(event);
            let _ = translate::turn_ended(event);
            let _ = translate::notice_of(event);
            let _ = translate::command_item(event);
            let _ = translate::attention_need(event);
            let _ = translate::block_item_id(event);
        }
        _ => {}
    }
}

proptest! {
    #[test]
    fn arbitrary_text_never_panics_the_parser(line in any::<String>()) {
        let _ = parse_line(&line);
    }

    #[test]
    fn arbitrary_json_never_panics_the_parser_or_translation(value in json_value()) {
        if let Ok(message) = parse_line(&value.to_string()) {
            translate_all(&message);
        }
        let wrapped = serde_json::json!({ "type": "event", "event": value });
        if let Ok(message) = parse_line(&wrapped.to_string()) {
            translate_all(&message);
        }
        let asked = serde_json::json!({ "type": "permission", "id": "1", "tool": "T", "input": value });
        if let Ok(message) = parse_line(&asked.to_string()) {
            translate_all(&message);
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic_the_splitter(chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..64), 0..8), limit in 0usize..32) {
        let mut splitter = LineSplitter::new(limit);
        for chunk in chunks {
            for line in splitter.push(&chunk) {
                prop_assert!(line.chars().map(char::len_utf16).sum::<usize>() <= limit);
            }
        }
    }
}
