use serde_json::json;

use super::*;

/// What codex-cli 0.163 printed for a one-file task on 2026-11-13, paths shortened.
const RECORDED: &str = r#"{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}
{"type":"item.completed","item":{"id":"item_0","type":"error","message":"Codex is ignoring 1 unrecognized configuration setting."}}
{"type":"turn.started"}
{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"I will create hello.txt.\n"}}
{"type":"item.started","item":{"id":"item_3","type":"command_execution","command":"/bin/zsh -lc \"python3 -c 'from pathlib import Path; Path(\\\"hello.txt\\\").write_text(\\\"hi\\\\n\\\")'\"","aggregated_output":"","exit_code":null,"status":"in_progress"}}
{"type":"item.completed","item":{"id":"item_3","type":"command_execution","command":"/bin/zsh -lc \"python3 -c 'from pathlib import Path; Path(\\\"hello.txt\\\").write_text(\\\"hi\\\\n\\\")'\"","aggregated_output":"","exit_code":0,"status":"completed"}}
{"type":"item.completed","item":{"id":"item_4","type":"agent_message","text":"done"}}
{"type":"turn.completed","usage":{"input_tokens":45999,"cached_input_tokens":36352,"output_tokens":389}}
"#;

fn lines(values: &[Value]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| format!("{value}\n").into_bytes())
        .collect()
}

#[test]
fn reads_what_codex_printed_for_a_real_task() {
    let mut reader = Reader::default();
    let said = reader.push(RECORDED.as_bytes());
    assert_eq!(
        said,
        [
            Said::Started {
                session: "01a1d6aa-a4c0-72a2-b06f-ce07465de3e5".into(),
                model: None
            },
            Said::ToolUse {
                step: r#"Bash python3 -c 'from pathlib import Path; Path(\"hello.txt\").write_text(\"hi\\n\")'"#
                    .into(),
                host_job: None
            },
            Said::Finished {
                text: "done".into(),
                is_error: false
            },
        ]
    );
    assert!(!reader.is_mid_step());
    assert_eq!(reader.complaint(), None, "warnings are not failures");
}

#[test]
fn a_command_is_a_step_under_way_until_it_completes() {
    let mut reader = Reader::default();
    reader.push(&lines(&[
        json!({"type": "item.started", "item": {"id": "c1", "type": "command_execution", "command": "bash -lc 'cargo test'", "status": "in_progress"}}),
    ]));
    assert!(reader.is_mid_step());
    let said = reader.push(&lines(&[
        json!({"type": "item.updated", "item": {"id": "c1", "type": "command_execution"}}),
        json!({"type": "item.completed", "item": {"id": "c1", "type": "command_execution", "command": "bash -lc 'cargo test'", "exit_code": 0}}),
    ]));
    assert!(said.is_empty(), "the step was told when it started");
    assert!(!reader.is_mid_step());
}

#[test]
fn file_changes_tool_calls_and_searches_are_steps() {
    let mut reader = Reader::default();
    let said = reader.push(&lines(&[
        json!({"type": "item.completed", "item": {"id": "f1", "type": "file_change", "changes": [
            {"path": "/Users/me/repo/src/app/login.ts", "kind": "update"},
            {"path": "/Users/me/repo/README.md", "kind": "add"}
        ], "status": "completed"}}),
        json!({"type": "item.started", "item": {"id": "m1", "type": "mcp_tool_call", "server": "docs", "tool": "search", "status": "in_progress"}}),
        json!({"type": "item.completed", "item": {"id": "w1", "type": "web_search", "query": "tokio select"}}),
        json!({"type": "item.completed", "item": {"id": "r1", "type": "reasoning", "text": "thinking"}}),
        json!({"type": "item.completed", "item": {"id": "t1", "type": "todo_list", "items": []}}),
    ]));
    let steps: Vec<String> = said
        .into_iter()
        .map(|said| match said {
            Said::ToolUse { step, .. } => step,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        steps,
        [
            "Edit .../src/app/login.ts (+1)",
            "mcp__docs__search",
            "WebSearch tokio select"
        ]
    );
    assert!(reader.is_mid_step(), "the tool call has not completed");
}

#[test]
fn a_failed_turn_is_an_error_with_what_codex_said() {
    let mut reader = Reader::default();
    let said = reader.push(&lines(&[
        json!({"type": "thread.started", "thread_id": "0199a213-81c0-7800-8aa1-bbab2a035a53"}),
        json!({"type": "error", "message": "Reconnecting... 1/5"}),
        json!({"type": "turn.failed", "error": {"message": "You've hit your usage limit. Try again in 2 hours."}}),
    ]));
    assert_eq!(
        said.last(),
        Some(&Said::Finished {
            text: "You've hit your usage limit. Try again in 2 hours.".into(),
            is_error: true
        })
    );
    assert_eq!(
        reader.complaint(),
        Some("You've hit your usage limit. Try again in 2 hours.")
    );
}

#[test]
fn a_last_message_cut_off_by_a_dropped_connection_is_the_report() {
    let mut reader = Reader::default();
    let said = reader.push(&lines(&[
        json!({"type": "thread.started", "thread_id": "0199a213-81c0-7800-8aa1-bbab2a035a53"}),
        json!({"type": "item.completed", "item": {"id": "item_1", "type": "agent_message", "text": "I will fix it."}}),
        json!({"type": "item.started", "item": {"id": "item_2", "type": "command_execution", "command": "cargo test"}}),
        json!({"type": "item.completed", "item": {"id": "item_2", "type": "command_execution", "command": "cargo test"}}),
        json!({"type": "item.completed", "item": {"id": "item_3", "type": "agent_message", "text": "## Done\nFixed it."}}),
        json!({"type": "turn.failed", "error": {"message": "stream disconnected before completion: error sending request"}}),
    ]));
    assert_eq!(
        said.last(),
        Some(&Said::Finished {
            text: "## Done\nFixed it.".into(),
            is_error: false
        })
    );
    // A message that was not the last word stays a failure.
    let mut reader = Reader::default();
    let said = reader.push(&lines(&[
        json!({"type": "item.completed", "item": {"id": "item_1", "type": "agent_message", "text": "I will fix it."}}),
        json!({"type": "item.started", "item": {"id": "item_2", "type": "command_execution", "command": "cargo test"}}),
        json!({"type": "turn.failed", "error": {"message": "stream disconnected before completion"}}),
    ]));
    assert!(matches!(
        said.last(),
        Some(Said::Finished { is_error: true, .. })
    ));
    // Nor does a failure that is not the connection's.
    let mut reader = Reader::default();
    let said = reader.push(&lines(&[
        json!({"type": "item.completed", "item": {"id": "item_1", "type": "agent_message", "text": "Done"}}),
        json!({"type": "turn.failed", "error": {"message": "You've hit your usage limit."}}),
    ]));
    assert!(matches!(
        said.last(),
        Some(Said::Finished { is_error: true, .. })
    ));
}

#[test]
fn skips_garbage_bad_ids_and_oversized_lines() {
    let mut reader = Reader::default();
    let mut output = b"WARNING: proceeding\n{\"type\":\"thread.started\",\"thread_id\":\"--resume x\"}\n{not json\n".to_vec();
    output.extend(vec![b'y'; super::super::super::lines::MAX_LINE + 1]);
    output.push(b'\n');
    output.extend(lines(&[
        json!({"type": "item.started", "item": {"id": "x".repeat(500), "type": "command_execution", "command": "ls"}}),
        json!({"type": "turn.completed"}),
    ]));
    let said = reader.push(&output);
    assert_eq!(
        said,
        [
            Said::ToolUse {
                step: "Bash ls".into(),
                host_job: None
            },
            Said::Finished {
                text: String::new(),
                is_error: false
            },
        ]
    );
    assert!(!reader.is_mid_step(), "an oversized id is not tracked");
}

#[test]
fn commands_lose_only_a_leading_shell_wrapper() {
    assert_eq!(command_shown("/bin/zsh -lc \"cargo test\""), "cargo test");
    assert_eq!(command_shown("bash -lc 'npm run build'"), "npm run build");
    assert_eq!(command_shown("git status"), "git status");
    assert_eq!(
        command_shown("echo 'sh -c x'"),
        "echo 'sh -c x'",
        "a shell inside the command stays"
    );
    assert_eq!(command_shown("/bin/zsh -lc \"a\nb\""), "a");
}

#[test]
fn a_refused_model_is_read_from_what_codex_said() {
    // As Codex reported it when a task asked for gpt-5.5 while signed in with ChatGPT.
    let said = r#"{"type":"error","status":400,"error":{"type":"invalid_request_error","message":"The 'gpt-5.5' model is not supported when using Codex with a ChatGPT account.","code":"model_not_found"}}"#;
    assert_eq!(
        refusal(said),
        Some(Refusal {
            model: Some("gpt-5.5".into()),
            reason: "The 'gpt-5.5' model is not supported when using Codex with a ChatGPT account."
                .into(),
        })
    );
    let prefixed = refusal(&format!("unexpected status 400 Bad Request: {said}")).unwrap();
    assert_eq!(prefixed.model.as_deref(), Some("gpt-5.5"));
    let plain = refusal("model_not_found: The model `gpt-x` does not exist; Codex's list").unwrap();
    assert_eq!(plain.model.as_deref(), Some("gpt-x"));
    assert_eq!(
        refusal("model_not_found").unwrap().model,
        None,
        "names no model"
    );
    for other in [
        r#"{"type":"error","status":400,"error":{"message":"bad","code":"invalid_value"}}"#,
        "workspace routing discovery unauthorized (401)",
        "",
    ] {
        assert_eq!(refusal(other), None, "{other}");
    }
}
