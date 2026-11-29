//! `protocol.test.ts`: what hooks did to an answer, prompts waiting in the terminal, tool
//! details and permission suggestions.

mod common;

use common::{assert_equal, assert_matches, parse, with};
use serde_json::{Value, json};

fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

mod organizations_hooks {
    use super::*;

    fn settled(fields: Value) -> Option<Value> {
        let mut raw = fields;
        raw["kind"] = json!("permission_settled");
        parse(&event(raw))
    }

    #[test]
    fn reads_a_refusal_and_a_call_to_confirm_in_the_terminal_each_with_its_reason() {
        assert_equal(
            settled(json!({ "id": "7", "outcome": "denied", "reason": "Refused by policy." })),
            &event(
                json!({ "kind": "permission_settled", "id": "7", "outcome": "denied", "reason": "Refused by policy." }),
            ),
        );
        assert_equal(
            settled(json!({ "id": "8", "outcome": "ask", "reason": "Confirm in the terminal." })),
            &event(
                json!({ "kind": "permission_settled", "id": "8", "outcome": "ask", "reason": "Confirm in the terminal." }),
            ),
        );
    }

    #[test]
    fn keeps_the_reason_to_300_characters_and_takes_none_for_none() {
        let long = settled(json!({ "id": "7", "outcome": "denied", "reason": "x".repeat(2000) }));
        assert_eq!(
            long.as_ref()
                .and_then(|line| line["event"]["reason"].as_str())
                .map(str::len),
            Some(300)
        );
        for reason in [None, Some(Value::Null), Some(json!(7)), Some(json!(["no"]))] {
            let raw = with(
                &json!({ "id": "7", "outcome": "ask" }),
                &[("reason", reason)],
            );
            assert_equal(
                settled(raw),
                &event(
                    json!({ "kind": "permission_settled", "id": "7", "outcome": "ask", "reason": "" }),
                ),
            );
        }
    }

    #[test]
    fn drops_one_that_does_not_say_which_request_or_says_an_outcome_it_does_not_know() {
        for fields in [
            json!({ "outcome": "denied" }),
            json!({ "id": "", "outcome": "denied" }),
            json!({ "id": 7, "outcome": "denied" }),
            json!({ "id": "i".repeat(257), "outcome": "denied" }),
            json!({ "id": "7" }),
            json!({ "id": "7", "outcome": "allowed" }),
            json!({ "id": "7", "outcome": "deny" }),
            json!({ "id": "7", "outcome": "Denied" }),
            json!({ "id": "7", "outcome": true }),
            json!({ "id": "7", "outcome": ["ask"] }),
        ] {
            assert_eq!(settled(fields.clone()), None, "{fields}");
        }
    }

    #[test]
    fn keeps_to_the_fields_it_knows() {
        assert_equal(
            settled(
                json!({ "id": "7", "outcome": "ask", "reason": "r", "tool": "Bash", "input": {} }),
            ),
            &event(
                json!({ "kind": "permission_settled", "id": "7", "outcome": "ask", "reason": "r" }),
            ),
        );
    }
}

mod a_prompt_waiting_in_the_terminal {
    use super::*;

    fn attention(fields: &[(&str, Option<Value>)]) -> Option<Value> {
        parse(&event(with(&json!({ "kind": "attention" }), fields)))
    }

    #[test]
    fn reads_why_claude_code_waits_what_it_says_and_whether_the_plugin_was_passed_by() {
        assert_equal(
            attention(&[
                ("reason", Some(json!("question"))),
                ("message", Some(json!("Which database?"))),
                ("skipped", Some(json!(true))),
            ]),
            &event(
                json!({ "kind": "attention", "reason": "question", "message": "Which database?", "skipped": true }),
            ),
        );
        for reason in ["question", "plan", "permission", "elicitation"] {
            assert_equal(
                attention(&[
                    ("reason", Some(json!(reason))),
                    ("message", Some(json!(""))),
                    ("skipped", Some(json!(false))),
                ]),
                &event(
                    json!({ "kind": "attention", "reason": reason, "message": "", "skipped": false }),
                ),
            );
        }
    }

    #[test]
    fn takes_a_missing_message_for_an_empty_one_and_keeps_a_long_one_to_300_characters() {
        for message in [None, Some(Value::Null), Some(json!(7)), Some(json!(["m"]))] {
            assert_matches(
                attention(&[("reason", Some(json!("plan"))), ("message", message)]),
                &json!({ "event": { "reason": "plan", "message": "" } }),
            );
        }
        let long = attention(&[
            ("reason", Some(json!("plan"))),
            ("message", Some(json!("x".repeat(2000)))),
        ]);
        assert_eq!(
            long.as_ref()
                .and_then(|line| line["event"]["message"].as_str())
                .map(str::len),
            Some(300)
        );
    }

    #[test]
    fn takes_the_plugin_not_to_have_been_passed_by_unless_it_says_so() {
        assert_equal(
            attention(&[
                ("reason", Some(json!("permission"))),
                ("message", Some(json!("m"))),
            ]),
            &event(
                json!({ "kind": "attention", "reason": "permission", "message": "m", "skipped": false }),
            ),
        );
    }

    #[test]
    fn drops_one_whose_word_on_being_passed_by_is_not_true_or_false() {
        for skipped in [
            json!("true"),
            json!("false"),
            json!(1),
            json!(0),
            Value::Null,
            json!(""),
            json!([]),
            json!({}),
        ] {
            assert_eq!(
                attention(&[
                    ("reason", Some(json!("question"))),
                    ("skipped", Some(skipped))
                ]),
                None
            );
        }
    }

    #[test]
    fn drops_one_that_waits_for_a_reason_it_does_not_know() {
        for reason in [
            None,
            Some(Value::Null),
            Some(json!("")),
            Some(json!("idle")),
            Some(json!("idle_prompt")),
            Some(json!("Question")),
            Some(json!(3)),
            Some(json!(["plan"])),
        ] {
            assert_eq!(
                attention(&[("reason", reason), ("skipped", Some(json!(true)))]),
                None
            );
        }
    }
}

mod details_and_suggestions {
    use super::*;

    fn detail() -> Value {
        json!({ "kind": "fetch", "url": "https://example.com/", "code": 200, "bytes": 10 })
    }

    fn end(fields: &[(&str, Option<Value>)]) -> Option<Value> {
        let base = json!({ "kind": "tool_end", "id": "t1", "isError": false, "text": "ok", "agent": null });
        parse(&event(with(&base, fields)))
    }

    #[test]
    fn takes_a_detail_only_from_a_main_loop_call_that_ended_well() {
        assert_matches(
            end(&[("detail", Some(detail()))]),
            &json!({ "event": { "detail": detail() } }),
        );
        let without: [&[(&str, Option<Value>)]; 4] = [
            &[("detail", Some(detail())), ("isError", Some(json!(true)))],
            &[
                ("detail", Some(detail())),
                ("agent", Some(json!("agent-1"))),
            ],
            &[(
                "detail",
                Some(json!({ "kind": "fetch", "url": "javascript:alert(1)" })),
            )],
            &[],
        ];
        for fields in without {
            let message = end(fields);
            assert_matches(message.clone(), &json!({ "event": { "kind": "tool_end" } }));
            assert!(message.is_some_and(|line| line["event"].get("detail").is_none()));
        }
    }

    #[test]
    fn reads_a_permissions_suggestions_and_none_for_a_question_or_a_plan() {
        let suggestion =
            json!({ "type": "setMode", "mode": "acceptEdits", "destination": "session" });
        let permission = |fields: &[(&str, Option<Value>)]| {
            parse(&with(
                &json!({ "type": "permission", "id": "7", "tool": "Bash", "input": {} }),
                fields,
            ))
        };
        assert_matches(
            permission(&[("suggestions", Some(json!([suggestion, "bad"])))]),
            &json!({ "suggestions": [suggestion, null] }),
        );
        assert_matches(permission(&[]), &json!({ "suggestions": [] }));
        assert_matches(
            permission(&[
                ("kind", Some(json!("plan"))),
                ("suggestions", Some(json!([suggestion]))),
            ]),
            &json!({ "suggestions": [] }),
        );
    }
}
