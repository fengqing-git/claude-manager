//! The plugin's answers to `fill_prompt`, and what was typed, as the queue's tests read them.

use cm_chat_proto::ConversationState;
use serde_json::json;

use super::{Harness, event};

/// The last `fill_prompt`'s id.
pub fn last_fill(harness: &Harness) -> String {
    let fills = harness.sent("fill_prompt");
    fills.last().expect("a fill")["requestId"]
        .as_str()
        .expect("an id")
        .to_owned()
}

/// The plugin's answer to the last `fill_prompt`, and the moment before the Enter.
pub fn filled(harness: &mut Harness, refusal: Option<&str>) {
    let request_id = last_fill(harness);
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id,
        "isFilled": refusal.is_none(), "refusal": refusal }),
    ));
    harness.advance(100);
}

/// The words filled into the terminal's box, in order.
pub fn entered(harness: &Harness) -> Vec<String> {
    harness
        .sent("fill_prompt")
        .iter()
        .map(|fill| fill["text"].as_str().unwrap_or_default().trim().to_owned())
        .collect()
}

pub fn enters(harness: &Harness) -> usize {
    harness
        .typed()
        .iter()
        .filter(|typed| *typed == "\r")
        .count()
}

pub fn queue_texts(harness: &Harness) -> Vec<(String, bool)> {
    harness
        .viewer()
        .queue
        .iter()
        .map(|entry| (entry.text.clone(), entry.is_failed))
        .collect()
}

pub fn state(harness: &Harness) -> ConversationState {
    harness.viewer().status.expect("a status").state
}

pub fn queued(text: &str) -> (String, bool) {
    (text.to_owned(), false)
}
