//! The desktop's `chatModel.answered.test.ts` reading of `answered`, the line the bridge sends
//! once it took an answer, against the Rust parser.

mod common;

use common::{assert_equal, assert_matches, parse};
use serde_json::{Value, json};

fn answered(fields: &[(&str, Value)]) -> Option<Value> {
    let mut raw = json!({ "type": "answered", "id": "3", "decision": "allow" });
    for (key, value) in fields {
        raw[*key] = value.clone();
    }
    parse(&raw)
}

#[test]
fn reads_the_decision_and_the_words_of_the_answer_cut_as_the_bridge_cuts_them() {
    assert_equal(
        answered(&[("label", json!("Allow once"))]),
        &json!({ "type": "answered", "id": "3", "decision": "allow", "label": "Allow once" }),
    );
    for decision in ["allow", "allow_session", "deny", "terminal"] {
        assert_matches(
            answered(&[("decision", json!(decision))]),
            &json!({ "decision": decision, "label": null }),
        );
    }
    for label in [json!(7), json!(""), Value::Null] {
        assert_matches(answered(&[("label", label)]), &json!({ "label": null }));
    }
    let long = answered(&[("label", json!("é".repeat(3000)))]);
    assert_eq!(
        long.as_ref()
            .and_then(|message| message["label"].as_str())
            .map(|label| label.chars().count()),
        Some(2000)
    );
}

#[test]
fn is_not_read_without_an_id_or_with_a_decision_the_bridge_never_sends() {
    for fields in [
        [("id", json!(""))],
        [("id", json!(3))],
        [("id", json!("x".repeat(257)))],
        [("decision", json!("always"))],
        [("decision", Value::Null)],
    ] {
        assert_eq!(answered(&fields), None, "{fields:?}");
    }
}
