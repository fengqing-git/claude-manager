//! Memory kept within bounds however much comes: the tasks in all, and the results remembered
//! for keys, without a command ever done twice.

mod support;

use cm_chat::conversation::Task;
use cm_chat_proto::limits::{KEPT_KEY_BYTES, KEPT_TASK_BYTES};
use cm_chat_proto::{CardState, ChatCommandResult, ItemBody};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, event, permission, tool_end, tool_start, turn_start};

/// What the tasks hold that grows with what the session does.
fn held(tasks: &[Task]) -> usize {
    tasks
        .iter()
        .map(|task| {
            task.result.len()
                + task
                    .steps
                    .iter()
                    .map(|step| step.output.len() + step.input.to_string().len())
                    .sum::<usize>()
        })
        .sum()
}

#[test]
fn keeps_the_tasks_within_their_bound_and_never_drops_one_that_runs() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    for agent in 0..4 {
        let call = format!("call-{agent}");
        let id = format!("a{agent}");
        harness.lines(vec![
            tool_start(&call, "Agent", json!({ "description": format!("agent {agent}") })),
            event(json!({ "kind": "agent_start", "tool": call, "agent": id, "description": "Look", "type": "Explore", "isBackground": true })),
        ]);
        for step in 0..200 {
            let step_id = format!("{id}-{step}");
            harness.lines(vec![
                event(
                    json!({ "kind": "tool_start", "id": step_id, "tool": "Write", "agent": id,
                    "input": { "file_path": "/w/a.rs", "content": "c".repeat(12_000) } }),
                ),
                tool_end(&step_id, json!({ "text": "o".repeat(9_000), "agent": id })),
            ]);
        }
        if agent < 3 {
            harness.line(event(
                json!({ "kind": "agent_end", "agent": id, "reason": "answer", "answer": "字".repeat(30_000) }),
            ));
        }
    }
    let tasks = harness.conversation.tasks();
    assert!(held(tasks) <= KEPT_TASK_BYTES, "{}", held(tasks));
    let running = tasks
        .iter()
        .find(|task| task.cli_id.as_deref() == Some("a3"))
        .expect("the running agent");
    assert_eq!(running.step_count, 200);
    assert!(!running.steps.is_empty());
    let oldest = tasks.first().expect("a task");
    assert!(oldest.steps.len() < 200, "{}", oldest.steps.len());
    assert!(
        tasks
            .iter()
            .filter(|task| task.cli_id.as_deref() != Some("a3"))
            .all(
                |task| task.result.len() <= cm_chat_proto::limits::DESKTOP_TASK_RESULT_BYTES
                    && task.result_total.is_some()
            )
    );
    let shown = harness.conversation.chat_desktop();
    assert!(
        cm_chat_proto::limits::encoded_len(&shown).expect("encodes")
            <= cm_chat_proto::limits::MAX_DESKTOP_BYTES
    );
}

fn unqueue(harness: &mut Harness, key: &str, entry: &str) -> ChatCommandResult {
    harness
        .command(
            key,
            json!({ "kind": "unqueue", "entry": entry, "isBackToBox": true }),
        )
        .expect("unqueued")
}

#[test]
fn gives_up_the_oldest_messages_given_back_but_never_does_a_command_twice() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    let text = |index: usize| format!("{index} {}", "字".repeat(150_000));
    let mut entries = Vec::new();
    for index in 0..12 {
        let result = harness.send(&format!("s{index}"), &text(index));
        assert!(
            matches!(result, Ok(ChatCommandResult::Queued { .. })),
            "{result:?}"
        );
        entries.push(harness.viewer().queue.last().expect("queued").id.clone());
    }
    for (index, entry) in entries.iter().enumerate() {
        let result = unqueue(&mut harness, &format!("u{index}"), entry);
        assert!(matches!(result, ChatCommandResult::Withdrawn { .. }));
    }
    assert!(harness.conversation.approx_bytes() < 4 * KEPT_KEY_BYTES);
    // The newest comes back whole; the oldest only says the message left the queue.
    assert_eq!(
        unqueue(&mut harness, "u11", &entries[11]),
        ChatCommandResult::Withdrawn {
            text: text(11),
            images: Vec::new()
        }
    );
    assert_eq!(
        unqueue(&mut harness, "u0", &entries[0]),
        ChatCommandResult::Done
    );
    assert!(harness.viewer().queue.is_empty());
    // A send sent again is never sent twice, however much was remembered since.
    let again = harness.send("s0", &text(0));
    assert!(
        matches!(again, Ok(ChatCommandResult::Queued { .. })),
        "{again:?}"
    );
    assert!(harness.viewer().queue.is_empty());
}

#[test]
fn tells_an_answer_that_came_too_late_the_card_as_it_now_stands() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), permission("4")]);
    let allow = json!({ "kind": "answer", "card": "request-4", "answer": { "kind": "permission", "decision": "allow" } });
    assert!(harness.command("k1", allow.clone()).is_ok());
    let late = harness.command("k2", allow.clone()).expect("an answer");
    assert!(matches!(late, ChatCommandResult::AlreadyAnswered { .. }));
    harness.line(event(
        json!({ "kind": "permission_settled", "id": "4", "outcome": "denied", "reason": "No." }),
    ));
    let Ok(ChatCommandResult::AlreadyAnswered { item }) = harness.command("k2", allow) else {
        panic!("not the card again");
    };
    let ItemBody::Card(card) = item.body else {
        panic!("not a card");
    };
    assert!(matches!(card.state, CardState::Settled { .. }), "{card:?}");
}
