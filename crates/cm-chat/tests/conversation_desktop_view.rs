//! `chat.desktop` as the contract gives it: the session's word on its organization, usage, MCP
//! servers, plan, commands, modes, announcements and tasks, within its bound, and a revision that
//! moves whenever any of it may have changed.

mod support;

use cm_chat_proto::AttentionReason;
use cm_chat_proto::desktop::{
    DesktopMarketplace, DesktopMcpStatus, DesktopPlanStatus, DesktopTaskKind, DesktopTaskState,
};
use cm_chat_proto::limits::{MAX_DESKTOP_BYTES, encoded_len};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, event, text, tool_end, tool_start, turn_start};

#[test]
fn gives_what_the_session_said_as_the_contract_does() {
    let mut harness = Harness::new();
    harness.lines(vec![
        json!({ "type": "ready", "pluginDir": "/p", "rendezvous": "/r.json", "cli": "2.1.325", "marketplace": "current" }),
        support::hello(),
        event(json!({ "kind": "usage", "context": { "tokens": 10, "window": 100, "percent": 10 }, "rateLimits": [], "cost": { "usd": 0.5 } })),
        event(json!({ "kind": "plan", "items": [{ "content": "Do it", "status": "in_progress" }] })),
        event(json!({ "kind": "commands", "list": [{ "name": "review", "description": "Review" }] })),
        event(json!({ "kind": "mcp", "servers": [{ "name": "github", "status": "connected", "tools": 7 }] })),
        event(json!({ "kind": "company_announcements", "texts": ["Welcome"], "isFromOrganization": true })),
        event(json!({ "kind": "attention", "reason": "elicitation", "message": "Sign in", "skipped": false })),
    ]);
    let desktop = harness.conversation.chat_desktop();
    assert_eq!(desktop.chat, *harness.conversation.chat());
    assert_eq!(desktop.org.marketplace, Some(DesktopMarketplace::Current));
    assert_eq!(desktop.usage.and_then(|usage| usage.cost_usd), Some(0.5));
    assert_eq!(desktop.plan[0].status, DesktopPlanStatus::InProgress);
    assert_eq!(desktop.commands[0].name, "review");
    let servers = desktop.mcp_servers.expect("servers");
    assert_eq!(
        (servers[0].status, servers[0].tools),
        (DesktopMcpStatus::Connected, Some(7))
    );
    let told = desktop.announcements.expect("announcements");
    assert_eq!(
        (told.texts, told.is_from_organization),
        (vec!["Welcome".to_owned()], true)
    );
    let attention = desktop.attention.expect("attention");
    assert_eq!(
        (attention.reason, attention.message.as_str()),
        (AttentionReason::Elicitation, "Sign in")
    );
    assert_eq!(desktop.modes.output_styles.len(), 5);
    harness.line(event(
        json!({ "kind": "company_announcements", "texts": [], "isFromOrganization": false }),
    ));
    assert_eq!(harness.conversation.chat_desktop().announcements, None);
}

#[test]
fn moves_its_revision_whenever_what_it_gives_may_have_changed() {
    let mut harness = Harness::started();
    let start = harness.conversation.desktop_revision();
    let unchanged = harness.conversation.chat_desktop();
    harness.line(event(
        json!({ "kind": "suggestion", "text": "run the tests" }),
    ));
    let suggested = harness.conversation.desktop_revision();
    assert!(suggested > start);
    assert_ne!(harness.conversation.chat_desktop(), unchanged);
    harness.lines(vec![turn_start("t"), text("t", "0", "streaming")]);
    let streamed = harness.conversation.desktop_revision();
    assert!(streamed > suggested);
    assert!(harness.conversation.chat_desktop().stream_chars > 0);
    harness.lines(vec![
        tool_start(
            "b",
            "Bash",
            json!({ "command": "make", "run_in_background": true }),
        ),
        tool_end("b", json!({ "task": { "id": "bash_1", "name": "make" } })),
    ]);
    assert!(harness.conversation.desktop_revision() > streamed);
    let task = &harness.conversation.chat_desktop().tasks[0];
    assert_eq!(
        (task.kind, task.state, task.cli_id.as_deref()),
        (
            DesktopTaskKind::Shell,
            DesktopTaskState::Running,
            Some("bash_1")
        )
    );
    let before = harness.conversation.desktop_revision();
    harness.screen(cm_chat::conversation::Observation::Mode(None));
    assert_eq!(
        harness.conversation.desktop_revision(),
        before,
        "nothing of it changed"
    );
}

#[test]
fn stays_within_its_bound_however_much_the_tasks_hold() {
    let mut harness = Harness::started();
    let output = "o".repeat(16 * 1024);
    for index in 0..60 {
        let call = format!("b{index}");
        harness.lines(vec![
            tool_start(&call, "Bash", json!({ "command": "make", "run_in_background": true })),
            tool_end(&call, json!({ "task": { "id": format!("bash_{index}"), "name": "make" } })),
            event(json!({ "kind": "task_output", "task": format!("bash_{index}"), "text": output.repeat(4) })),
        ]);
    }
    let desktop = harness.conversation.chat_desktop();
    assert!(encoded_len(&desktop).expect("encodes") <= MAX_DESKTOP_BYTES);
    assert_eq!(
        desktop.tasks.last().map(|task| task.id.as_str()),
        Some("b59")
    );
    assert!(
        desktop
            .tasks
            .iter()
            .all(|task| task.result.len() <= 64 * 1024)
    );
}
