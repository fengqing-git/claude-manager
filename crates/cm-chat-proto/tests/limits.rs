//! The size limits and the cuts that keep to them.

mod common;

use cm_chat_proto::limits::{self, Bounded};
use cm_chat_proto::{ChatEvent, ChatEventBody, ViewerKind};
use common::at;
use serde_json::json;

#[test]
fn keeps_an_item_text_within_its_limits_and_says_how_long_the_whole_is() {
    let short = limits::bound_text(
        "hi",
        limits::MAX_ASSISTANT_ITEM_BYTES,
        limits::MAX_ASSISTANT_BYTES,
    );
    assert_eq!(
        short,
        Bounded {
            text: "hi".to_owned(),
            total: None
        }
    );
    let long = "字".repeat(30_000);
    let cut = limits::bound_text(
        &long,
        limits::MAX_ASSISTANT_ITEM_BYTES,
        limits::MAX_ASSISTANT_BYTES,
    );
    assert!(cut.text.len() <= limits::MAX_ASSISTANT_ITEM_BYTES);
    assert!(long.starts_with(&cut.text));
    assert_eq!(cut.total, Some(90_000));
    let huge = "x".repeat(limits::MAX_THINKING_BYTES + 10);
    let thinking = limits::bound_text(
        &huge,
        limits::MAX_THINKING_ITEM_BYTES,
        limits::MAX_THINKING_BYTES,
    );
    assert_eq!(thinking.text.len(), limits::MAX_THINKING_ITEM_BYTES);
    assert_eq!(thinking.total, Some(limits::MAX_THINKING_BYTES as u32));
}

#[test]
fn cuts_each_string_of_a_tool_input_and_then_the_whole() {
    let input = json!({ "command": "x".repeat(20_000), "n": 3 });
    let bounded = limits::bound_tool_input(&input);
    assert_eq!(
        bounded["command"].as_str().map(str::len),
        Some(limits::MAX_TOOL_STRING_BYTES)
    );
    assert_eq!(bounded["n"], 3);
    let many = json!({ "a": "x".repeat(16_000), "b": "y".repeat(16_000), "c": "z".repeat(16_000) });
    let whole = limits::bound_tool_input(&many);
    let truncated = whole["truncated"]
        .as_str()
        .expect("the start of the input, as text");
    assert!(truncated.starts_with("{\"a\":\"xxx"));
    assert!(whole.to_string().len() <= limits::MAX_TOOL_INPUT_BYTES);
    let quoted = json!({ "q": "\"".repeat(16_000), "r": "\\".repeat(16_000) });
    assert!(limits::bound_tool_input(&quoted).to_string().len() <= limits::MAX_TOOL_INPUT_BYTES);
}

#[test]
fn makes_one_short_line_of_a_target() {
    assert_eq!(limits::one_line("pnpm test\nrm -rf /"), "pnpm test");
    assert_eq!(limits::one_line("  a\u{7}b\r\nc"), "ab");
    assert_eq!(
        limits::one_line(&"y".repeat(500)).chars().count(),
        limits::MAX_LINE_CHARS
    );
    assert_eq!(
        limits::queue_preview(&"q".repeat(3000)).len(),
        limits::MAX_QUEUE_PREVIEW_CHARS
    );
}

#[test]
fn measures_events_against_each_viewers_batch() {
    let event = ChatEvent {
        seq: 1,
        at: at(),
        body: ChatEventBody::TextAppended {
            id: "a".to_owned(),
            text: "x".repeat(40_000),
        },
    };
    let size = limits::encoded_len(&event).expect("serializes");
    assert_eq!(
        size,
        serde_json::to_string(&event).expect("serializes").len()
    );
    assert!(size > limits::batch_limit(ViewerKind::Phone));
    assert!(size < limits::batch_limit(ViewerKind::Desktop));
    assert!(size < limits::MAX_EVENT_BYTES);
    let long = "x".repeat(40_000);
    let pieces = limits::split_text(&long, 16 * 1024);
    assert_eq!(pieces.len(), 3);
    assert_eq!(pieces.concat().len(), 40_000);
}

#[test]
fn checks_keys_and_image_sizes() {
    for key in ["k", "K-1_z", &"k".repeat(64)] {
        assert!(limits::is_valid_key(key), "{key}");
    }
    for key in ["", "k 1", "k.1", "鍵", &"k".repeat(65)] {
        assert!(!limits::is_valid_key(key), "{key}");
    }
    assert_eq!(limits::base64_len(3), 4);
    assert_eq!(limits::base64_len(4), 8);
    assert_eq!(limits::base64_len(limits::MAX_IMAGE_BYTES), 11_184_812);
}
