use serde_json::json;

use super::*;

fn title(text: &str) -> Option<String> {
    command_title(text).and_then(|found| found.title)
}

#[test]
fn a_command_s_title_is_the_command_as_it_was_typed() {
    for (text, expected) in [
        (
            "<command-message>code-review</command-message>\n<command-name>/code-review</command-name>",
            "/code-review",
        ),
        (
            "<command-name>/code-review</command-name>\n            \
             <command-message>code-review</command-message>\n            \
             <command-args>high  the login</command-args>",
            "/code-review high the login",
        ),
        // A skill's name was once written without its slash.
        (
            "<command-message>The \"pdf\" skill is loading</command-message>\n<command-name>pdf</command-name>",
            "/pdf",
        ),
        (
            "<command-name>/tools:check</command-name><command-args></command-args>",
            "/tools:check",
        ),
        ("<bash-input>npm  test</bash-input>", "! npm test"),
    ] {
        assert_eq!(title(text).as_deref(), Some(expected), "{text}");
    }
}

#[test]
fn the_words_after_a_command_go_by_the_rules_of_a_message_s_title() {
    let given = |typed: &str| {
        title(&format!(
            "<command-name>/fix</command-name><command-args>{typed}</command-args>"
        ))
    };
    for (typed, expected) in [
        ("the login\nand the tests", "/fix the login"),
        (
            "<pasted_content id=\"1\">\nTraceback\n</pasted_content>\n幫我看",
            "/fix 幫我看",
        ),
        ("/review the diff", "/fix /review the diff"),
        ("5m /review", "/fix 5m /review"),
        ("---", "/fix"),
    ] {
        assert_eq!(given(typed).as_deref(), Some(expected), "{typed}");
    }
    let long = given(&"字".repeat(300)).unwrap();
    assert_eq!(long.chars().count(), MAX_TITLE);
    assert!(long.starts_with("/fix 字"));
    let cut = "<command-name>/fix</command-name><command-args>the login";
    assert_eq!(title(cut).as_deref(), Some("/fix the login"));
}

#[test]
fn only_what_claude_code_writes_for_a_command_is_one() {
    for text in [
        "",
        "Fix the login",
        "/code-review",
        "What does <command-name>/model</command-name> do?",
        "<command-message>no name</command-message>",
        "<command-name> / </command-name>",
        "<bash-input> </bash-input>",
        "<bash-stdout>ok</bash-stdout><bash-stderr></bash-stderr>",
        "<local-command-stdout>Set model</local-command-stdout>",
    ] {
        assert_eq!(title(text), None, "{text}");
    }
}

#[test]
fn a_reply_is_claude_s_own_words_or_a_tool_it_used() {
    let said =
        |content: serde_json::Value| json!({"type": "assistant", "message": {"content": content}});
    let text = json!([{"type": "text", "text": "Done."}]);
    let tool = json!([{"type": "thinking", "thinking": "plan"},
        {"type": "tool_use", "id": "t", "name": "Bash", "input": {}}]);
    assert!(is_reply(&said(text.clone())));
    assert!(is_reply(&said(tool)));

    let with = |field: &str, value: serde_json::Value| {
        let mut record = said(text.clone());
        record[field] = value;
        record
    };
    let mut placeholder = said(text.clone());
    placeholder["message"]["model"] = SYNTHETIC_MODEL.into();
    for record in [
        said(json!([{"type": "thinking", "thinking": "plan"}])),
        said(json!([{"type": "text", "text": " \n"}])),
        said(json!([])),
        placeholder,
        with("isApiErrorMessage", json!(true)),
        with("isSidechain", json!(true)),
        with("type", json!("user")),
        json!({"type": "assistant"}),
    ] {
        assert!(!is_reply(&record), "{record}");
    }
}
