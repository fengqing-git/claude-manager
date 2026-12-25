//! Records of every shape the reader decides on, for property tests and the cross-check.

use proptest::prelude::*;
use serde_json::{Value, json};

use super::PNG;

pub fn id() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(json!("a")),
        Just(json!("b")),
        Just(json!("c")),
        Just(json!("d")),
        Just(Value::Null),
        Just(json!(1)),
    ]
}

/// A message's text among the marks Claude Code writes around a paste, whole or not.
fn pasted() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "a",
        "a",
        "a b",
        " ",
        "\n",
        "\n\n",
        "[Image #1] ",
        "<pasted_content id=\"d590\">\n",
        "<pasted_content id=\"d590\">\n",
        "\n</pasted_content id=\"d590\">",
        "\n</pasted_content id=\"d590\">",
        "\n\n<pasted_content id=\"d590\">\na\n</pasted_content id=\"d590\">\n",
        "<pasted_content id=\"0a1b\">\n",
        "\n</pasted_content id=\"0a1b\">\n",
        "</pasted_content>",
        "<\\pasted_content id=\"d590\">\n",
    ]);
    prop::collection::vec(piece, 0..8).prop_map(|pieces| pieces.concat())
}

pub fn block() -> impl Strategy<Value = Value> {
    let call = prop_oneof![
        Just(json!("t1")),
        Just(json!("t2")),
        Just(json!("../t")),
        Just(Value::Null)
    ];
    prop_oneof![
        "[a-z <>\\[\\]#0-9]{0,12}".prop_map(|text| json!({"type": "text", "text": text})),
        Just(json!({"type": "text", "text": "[Request interrupted by user]"})),
        "[a-z ]{0,8}".prop_map(|text| json!({"type": "thinking", "thinking": text})),
        (call.clone(), prop_oneof![Just("Read"), Just("Agent"), Just("EnterWorktree")]).prop_map(
            |(id, name)| json!({"type": "tool_use", "id": id, "name": name, "input": {"path": "/r/.claude/worktrees/w"}})
        ),
        (call, any::<bool>()).prop_map(|(id, is_error)| {
            json!({"type": "tool_result", "tool_use_id": id, "is_error": is_error, "content": "out"})
        }),
        Just(json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": PNG}})),
        Just(json!({"type": "image", "source": "nothing"})),
        Just(json!("loose")),
    ]
}

pub fn record() -> impl Strategy<Value = Value> {
    let kind = prop_oneof![
        4 => Just("user"),
        4 => Just("assistant"),
        1 => Just("system"),
        1 => Just("ai-title"),
    ];
    let content = prop_oneof![
        5 => prop::collection::vec(block(), 1..5).prop_map(Value::Array),
        2 => "[a-z ]{0,10}".prop_map(Value::String),
        2 => pasted().prop_map(Value::String),
        1 => Just(json!("<task-notification><tool-use-id>t1</tool-use-id><status>failed</status><result>r</result>")),
        1 => Just(json!("<command-name>/review</command-name>\n<command-args>all</command-args>")),
        1 => Just(json!(7)),
    ];
    let extra = prop_oneof![
        8 => Just(json!({})),
        1 => Just(json!({"isSidechain": true})),
        1 => Just(json!({"isMeta": true})),
        1 => Just(json!({"origin": {"kind": "task-notification"}})),
        1 => Just(json!({"toolUseResult": {"agentId": "x"}})),
        1 => Just(json!({"toolUseResult": {"handback": 1}})),
        1 => Just(json!({"logicalParentUuid": "a", "timestamp": "2026-11-17T08:00:00Z"})),
        1 => Just(json!({"aiTitle": "named", "message": {"id": "m"}})),
    ];
    (kind, id(), id(), content, extra).prop_map(|(kind, uuid, parent, content, extra)| {
        let mut record = json!({"type": kind, "uuid": uuid, "parentUuid": parent,
            "message": {"id": "m1", "content": content}});
        if let (Some(record), Some(extra)) = (record.as_object_mut(), extra.as_object()) {
            record.extend(extra.clone());
        }
        record
    })
}

/// What was put in while Claude was working: a person's words, somebody else's, and no words.
fn put_in() -> impl Strategy<Value = Value> {
    let prompt = prop_oneof![
        3 => "[a-z ]{0,10}".prop_map(Value::String),
        1 => pasted().prop_map(Value::String),
        2 => prop::collection::vec(block(), 1..3).prop_map(Value::Array),
        1 => Just(json!(7)),
    ];
    let mode = prop_oneof![4 => Just("prompt"), 1 => Just("task-notification")];
    let origin = prop_oneof![
        3 => Just(json!({"kind": "human"})),
        1 => Just(json!({"kind": "peer"})),
        1 => Just(Value::Null),
    ];
    (prompt, mode, origin).prop_map(|(prompt, mode, origin)| {
        json!({"type": "attachment", "attachment": {"type": "queued_command",
            "commandMode": mode, "prompt": prompt, "origin": origin}})
    })
}

/// A call's result that says which task it goes on as, and the ends of tasks: in a message of
/// their own or put in among others, naming the task, the call, both or neither.
fn of_a_task() -> impl Strategy<Value = Value> {
    let task = || prop::sample::select(vec!["k1", "k2"]);
    let call = || prop::sample::select(vec!["t1", "t2"]);
    let named = prop_oneof![
        3 => task().prop_map(|task| format!("<task-id>{task}</task-id>")),
        1 => call().prop_map(|call| format!("<tool-use-id>{call}</tool-use-id>")),
        1 => (task(), call()).prop_map(|(task, call)| {
            format!("<task-id>{task}</task-id><tool-use-id>{call}</tool-use-id>")
        }),
        1 => Just(String::new()),
    ];
    let end = (named, any::<bool>()).prop_map(|(named, is_put_in)| {
        let words = format!("{named}<status>completed</status><result>r</result>");
        let origin = json!({"kind": "task-notification"});
        if is_put_in {
            json!({"type": "attachment", "attachment": {"prompt": words, "origin": origin}})
        } else {
            json!({"type": "user", "origin": origin, "message": {"content": words}})
        }
    });
    let moved = (task(), call()).prop_map(|(task, call)| {
        let words = format!("MCP tool \"host/run\" was moved to the background as task {task}.");
        json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": call, "content": words}]}})
    });
    prop_oneof![2 => end, 1 => moved]
}

/// A run of records that mostly chain one to the one before, as a conversation does, with
/// rewinds to earlier ones, records without a parent, and uuids used twice.
pub fn transcript() -> impl Strategy<Value = Vec<Value>> {
    chained(prop_oneof![8 => record(), 1 => put_in()])
}

/// [`transcript`] with calls that go on in the background, which `history.py` knows less of.
pub fn transcript_with_tasks() -> impl Strategy<Value = Vec<Value>> {
    chained(prop_oneof![record(), of_a_task()])
}

fn chained(record: impl Strategy<Value = Value>) -> impl Strategy<Value = Vec<Value>> {
    prop::collection::vec((record, 0_u8..10, any::<prop::sample::Index>()), 0..40).prop_map(
        |rows| {
            rows.into_iter()
                .enumerate()
                .map(|(at, (mut record, choice, pick))| {
                    if choice < 9 {
                        record["uuid"] = json!(format!("r{at}"));
                    }
                    match choice {
                        0..=6 if at > 0 => record["parentUuid"] = json!(format!("r{}", at - 1)),
                        7 if at > 0 => record["parentUuid"] = json!(format!("r{}", pick.index(at))),
                        8 => record["parentUuid"] = Value::Null,
                        _ => {}
                    }
                    record
                })
                .collect()
        },
    )
}
