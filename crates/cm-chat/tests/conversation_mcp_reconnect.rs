//! Reconnecting an MCP server from the desktop's panel or a phone: the plugin runs the CLI's own
//! `/mcp reconnect` and answers with its words, and what became of it is kept with the command's
//! key, as for the switches (`remote.md`, `chat.setting`).

mod support;

use cm_chat::conversation::CommandRefused;
use cm_chat_proto::ChatCommandResult;
use cm_chat_proto::desktop::DesktopOutcomeResult;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, event};

fn reconnect(
    harness: &mut Harness,
    key: &str,
    server: &str,
) -> cm_chat::conversation::CommandOutcome {
    harness.desktop_command(key, json!({ "kind": "reconnectMcp", "server": server }))
}

fn answer(request_id: &Value, server: &str, text: &str) -> Value {
    event(
        json!({ "kind": "mcp_reconnect", "requestId": request_id, "server": server, "text": text }),
    )
}

/// The newest outcome: its key, which command it was, how it came out and why not.
fn last_outcome(
    harness: &Harness,
) -> Option<(String, Value, DesktopOutcomeResult, Option<String>)> {
    harness
        .conversation
        .chat_desktop()
        .outcomes
        .last()
        .map(|outcome| {
            (
                outcome.key.clone(),
                serde_json::to_value(outcome.action).expect("an action is a word"),
                outcome.result,
                outcome.reason.clone(),
            )
        })
}

fn outcome(
    key: &str,
    result: DesktopOutcomeResult,
) -> Option<(String, Value, DesktopOutcomeResult, Option<String>)> {
    Some((key.to_owned(), json!("reconnectMcp"), result, None))
}

#[test]
fn a_reconnect_the_cli_answered_is_done_under_its_key_once() {
    let mut harness = Harness::started();
    assert_eq!(
        reconnect(&mut harness, "m1", "github").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        reconnect(&mut harness, "m1", "github").ok(),
        Some(ChatCommandResult::Done),
        "the same key again"
    );
    let sent = harness.sent("reconnect_mcp");
    assert_eq!(sent.len(), 1, "one reconnect for one key: {sent:?}");
    assert_eq!(sent[0]["server"], "github");
    let request_id = sent[0]["requestId"].clone();
    assert!(request_id.is_string(), "{sent:?}");
    assert_eq!(last_outcome(&harness), None, "nothing until the CLI says");

    harness.line(answer(
        &json!("other-1"),
        "github",
        "Reconnected to github.",
    ));
    assert_eq!(last_outcome(&harness), None, "another request's answer");
    harness.line(answer(&request_id, "github", "Reconnected to github."));
    assert_eq!(
        last_outcome(&harness),
        outcome("m1", DesktopOutcomeResult::Done)
    );
    harness.advance(120_000);
    assert_eq!(
        harness.conversation.chat_desktop().outcomes.len(),
        1,
        "answered once"
    );
}

#[test]
fn a_reconnect_the_cli_never_ran_failed_and_one_it_never_answered_is_unconfirmed() {
    let mut unknown = Harness::started();
    reconnect(&mut unknown, "m1", "all").ok();
    let request_id = unknown.sent("reconnect_mcp")[0]["requestId"].clone();
    unknown.line(answer(&request_id, "all", "  "));
    assert_eq!(
        last_outcome(&unknown),
        outcome("m1", DesktopOutcomeResult::Failed)
    );

    let mut silent = Harness::started();
    reconnect(&mut silent, "m2", "github").ok();
    silent.advance(10_000);
    assert_eq!(last_outcome(&silent), None, "the CLI may take its time");
    silent.advance(60_000);
    assert_eq!(
        last_outcome(&silent),
        outcome("m2", DesktopOutcomeResult::Unconfirmed)
    );
}

/// The plugin lets the turn end first, however long it takes.
#[test]
fn what_the_cli_says_after_a_long_turn_takes_the_place_of_unconfirmed() {
    for (words, result) in [
        ("Reconnected to thing", DesktopOutcomeResult::Done),
        ("Couldn't reconnect to thing", DesktopOutcomeResult::Failed),
    ] {
        let mut harness = Harness::started();
        reconnect(&mut harness, "m1", "thing").ok();
        let request_id = harness.sent("reconnect_mcp")[0]["requestId"].clone();
        harness.advance(600_000);
        assert_eq!(
            last_outcome(&harness),
            outcome("m1", DesktopOutcomeResult::Unconfirmed)
        );
        harness.line(answer(&request_id, "thing", words));
        assert_eq!(last_outcome(&harness), outcome("m1", result), "{words}");
        let outcomes = &harness.conversation.chat_desktop().outcomes;
        assert_eq!(outcomes.len(), 1, "one for one command: {outcomes:?}");
    }
}

/// Each as Claude Code 2.1.356 said it.
#[test]
fn a_reconnect_is_done_only_when_the_cli_says_every_server_is_connected() {
    const DONE: DesktopOutcomeResult = DesktopOutcomeResult::Done;
    const FAILED: DesktopOutcomeResult = DesktopOutcomeResult::Failed;
    for (server, words, result) in [
        ("thing", "Reconnected to thing", DONE),
        // Older versions.
        ("thing", "Successfully reconnected to thing", DONE),
        ("of 2", "Reconnected to of 2", DONE),
        ("all", "Reconnected 1 of 1 MCP server", DONE),
        ("all", "Reconnected 2 of 2 MCP servers", DONE),
        ("all", "No MCP servers need reconnecting", DONE),
        ("thing", "Couldn't reconnect to thing", FAILED),
        ("thing", "thing needs sign-in. Use /mcp to sign in.", FAILED),
        (
            "mine",
            "\"mine\" is disabled — enable it in /mcp first",
            FAILED,
        ),
        ("newer", "MCP server \"newer\" not found", FAILED),
        (
            "all",
            "Reconnected 0 of 3 MCP servers (3 still not connected · run /mcp to check)",
            FAILED,
        ),
        (
            "all",
            "Reconnected 1 of 2 MCP servers (1 still not connected · run /mcp to check)",
            FAILED,
        ),
        ("stranger", "", FAILED),
    ] {
        let mut harness = Harness::started();
        reconnect(&mut harness, "m1", server).ok();
        let request_id = harness.sent("reconnect_mcp")[0]["requestId"].clone();
        harness.line(answer(&request_id, server, words));
        assert_eq!(last_outcome(&harness), outcome("m1", result), "{words}");
    }
}

#[test]
fn nothing_is_reconnected_before_the_cli_said_hello() {
    let mut early = Harness::new();
    let refused = reconnect(&mut early, "m1", "github");
    assert!(
        matches!(refused, Err(CommandRefused::NotReady)),
        "{refused:?}"
    );
    assert!(early.sent("reconnect_mcp").is_empty());
}
