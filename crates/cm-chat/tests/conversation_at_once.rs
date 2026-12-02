//! A person's message during a turn, in a conversation that answers it at once: entered for the
//! CLI's next step ahead of the daemon's own, what runs moved to the background for it, the turn
//! stopped when it stays unread, and then the next prompt exactly once, whatever the CLI did.

mod support;

use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ConversationState, ItemBody, QueuedStage, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, enters, filled, last_fill, queue_texts, queued, state};
use support::{
    Harness, config, event, hello, permission, ready, text, tool_end, tool_start, turn_end,
    turn_start, user,
};

const CTRL_B: &str = "\u{2}";

fn started(person: PersonMessages) -> Harness {
    let mut harness = Harness::with(cm_chat::conversation::Config { person, ..config() });
    harness.line(ready());
    harness.line(hello());
    harness.requests.clear();
    harness
}

/// A conversation that answers at once, with a turn under way.
fn working() -> Harness {
    let mut harness = started(PersonMessages::AtOnce);
    harness.line(turn_start("t1"));
    harness.line(step());
    harness
}

fn step() -> Value {
    event(json!({ "kind": "step", "model": "opus", "effort": "high" }))
}

fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read",
        "text": format!("<system-reminder>\nThe user sent a new message while you were working:\n{words}\n\nThis is how Claude Code surfaces messages the user sends mid-turn.\n</system-reminder>") }))
}

fn compact(is_on: bool) -> Value {
    event(json!({ "kind": "compact", "isOn": is_on }))
}

/// `words` are entered in the box, and the CLI says it took them.
fn hand(harness: &mut Harness, key: &str, words: &str) {
    harness.send(key, words).ok();
    filled(harness, None);
    harness.line(user(words));
}

/// The card is over.
fn settled(id: &str) -> Value {
    json!({ "type": "permission_cancel", "id": id, "reason": "aborted" })
}

fn presses(harness: &Harness) -> usize {
    harness
        .typed()
        .iter()
        .filter(|typed| *typed == CTRL_B)
        .count()
}

fn aborts(harness: &Harness) -> Vec<Value> {
    harness.sent("abort")
}

fn stages(harness: &Harness) -> Vec<(String, Option<QueuedStage>)> {
    harness
        .viewer()
        .queue
        .iter()
        .map(|entry| (entry.text.clone(), entry.stage))
        .collect()
}

fn stage(harness: &Harness) -> Option<QueuedStage> {
    stages(harness).first().and_then(|(_, stage)| *stage)
}

/// The rows of the conversation that a person wrote.
fn notices(harness: &Harness) -> Vec<String> {
    harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::Notice { code, .. } => Some(code),
            _ => None,
        })
        .collect()
}

fn rows(harness: &Harness) -> Vec<String> {
    harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::User { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

/// The plugin looked at the box.
fn looked(harness: &mut Harness, refusal: Option<&str>) {
    let fills = harness.sent("fill_prompt");
    assert!(
        fills.last().expect("a look")["over"].is_string(),
        "{fills:?}"
    );
    let request_id = last_fill(harness);
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id,
        "isFilled": refusal.is_none(), "refusal": refusal }),
    ));
    harness.advance(100);
}

#[test]
fn goes_in_at_once_and_is_shown_as_handed_until_it_is_read() {
    let mut harness = working();
    harness.send("k1", "How far are you?").ok();
    assert_eq!(entered(&harness), ["How far are you?"]);
    assert_eq!(
        stages(&harness),
        [("How far are you?".to_owned(), Some(QueuedStage::Waiting))],
        "known from the moment it was sent"
    );
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    harness.line(user("How far are you?"));
    assert_eq!(
        stages(&harness),
        [("How far are you?".to_owned(), Some(QueuedStage::Handed))]
    );
    assert!(
        rows(&harness).is_empty(),
        "its submission is not its reading"
    );
    harness.line(read("How far are you?"));
    assert!(harness.viewer().queue.is_empty());
    assert_eq!(rows(&harness), ["How far are you?"]);
    harness.advance(60_000);
    assert!(aborts(&harness).is_empty() && presses(&harness) == 0);
}

#[test]
fn an_account_chat_still_waits_for_the_turns_end() {
    let mut harness = started(PersonMessages::AfterTurn);
    harness.line(turn_start("t1"));
    harness.send("k1", "later").ok();
    harness.advance(60_000);
    assert!(entered(&harness).is_empty());
    assert_eq!(stages(&harness), [("later".to_owned(), None)]);
    assert!(aborts(&harness).is_empty() && presses(&harness) == 0);
    harness.line(turn_end("t1", "answer"));
    assert_eq!(entered(&harness), ["later"]);
}

#[test]
fn a_member_gets_it_at_its_next_step_and_is_never_interrupted() {
    let mut harness = started(PersonMessages::NextStep);
    harness.line(turn_start("t1"));
    harness.line(step());
    harness.line(tool_start("c1", "Bash", json!({ "command": "make" })));
    hand(&mut harness, "k1", "Use the other API");
    assert_eq!(stage(&harness), Some(QueuedStage::Handed));
    harness.advance(60_000);
    assert!(aborts(&harness).is_empty() && presses(&harness) == 0);
    harness.lines(vec![
        tool_end("c1", json!({})),
        step(),
        text("t1", "1.0", "Yes"),
    ]);
    assert!(harness.viewer().queue.is_empty());
    assert_eq!(rows(&harness), ["Use the other API"]);
}

#[test]
fn a_command_goes_to_the_background_after_two_seconds_and_nothing_is_stopped() {
    let mut harness = working();
    harness.line(tool_start("c1", "Bash", json!({ "command": "make" })));
    harness.advance(5_000);
    hand(&mut harness, "k1", "How far are you?");
    harness.advance(1_800);
    assert_eq!(presses(&harness), 0);
    harness.advance(200);
    assert_eq!(presses(&harness), 1, "Ctrl+B");
    assert_eq!(stage(&harness), Some(QueuedStage::Backgrounding));
    // The command goes on in the background, and the turn with a step that reads the message.
    harness.lines(vec![
        tool_end(
            "c1",
            json!({ "task": { "id": "b1", "name": "make", "kind": "shell" } }),
        ),
        read("How far are you?"),
        step(),
        text("t1", "1.0", "Half way."),
    ]);
    assert_eq!(rows(&harness), ["How far are you?"]);
    assert!(harness.viewer().queue.is_empty());
    harness.advance(60_000);
    assert_eq!((presses(&harness), aborts(&harness).len()), (1, 0));
}

#[test]
fn a_command_is_moved_only_once_it_ran_long_enough_for_the_clis_key() {
    let mut harness = working();
    hand(&mut harness, "k1", "How far are you?");
    harness.advance(1_500);
    harness.line(tool_start("c1", "Bash", json!({ "command": "make" })));
    harness.advance(2_400);
    assert_eq!(presses(&harness), 0);
    harness.advance(100);
    assert_eq!(presses(&harness), 1);
}

#[test]
fn a_foreground_subagent_is_moved_and_a_background_one_is_not() {
    let mut harness = working();
    harness.line(tool_start(
        "a1",
        "Agent",
        json!({ "description": "Look", "run_in_background": true }),
    ));
    hand(&mut harness, "k1", "Stop, wrong folder");
    harness.advance(6_000);
    assert_eq!(presses(&harness), 0, "it runs in the background already");
    harness.line(tool_start("a2", "Agent", json!({ "description": "Look" })));
    harness.advance(2_500);
    assert_eq!(presses(&harness), 1);
}

#[test]
fn calls_the_cli_cannot_move_are_waited_for() {
    let mut harness = working();
    harness.line(tool_start("e1", "Edit", json!({ "file_path": "/w/a" })));
    hand(&mut harness, "k1", "Wait");
    harness.advance(5_000);
    assert_eq!(presses(&harness), 0);
    harness.lines(vec![
        tool_end("e1", json!({})),
        step(),
        text("t1", "1.0", "Waiting."),
    ]);
    assert_eq!(
        rows(&harness),
        ["Wait"],
        "read by the step that began since"
    );
    harness.advance(60_000);
    assert!(aborts(&harness).is_empty());
}

#[test]
fn a_response_under_way_has_not_read_it_and_the_next_step_has() {
    let mut harness = working();
    harness.line(text("t1", "0.0", "Let me"));
    hand(&mut harness, "k1", "Which file?");
    harness.lines(vec![
        text("t1", "0.0", " think"),
        text("t1", "0.1", "more"),
        tool_start("c1", "Read", json!({ "file_path": "/w/a" })),
    ]);
    assert!(rows(&harness).is_empty(), "all of one response");
    harness.lines(vec![tool_end("c1", json!({})), step()]);
    assert!(rows(&harness).is_empty(), "nothing put out yet");
    harness.line(text("t1", "1.0", "auth.rs"));
    assert_eq!(rows(&harness), ["Which file?"]);
}

#[test]
fn without_steps_the_first_output_after_the_calls_that_ran_has_read_it() {
    let mut harness = started(PersonMessages::AtOnce);
    harness.line(turn_start("t1"));
    harness.line(tool_start("c1", "Read", json!({})));
    hand(&mut harness, "k1", "Which file?");
    harness.line(tool_start("c2", "Read", json!({})));
    assert!(rows(&harness).is_empty());
    harness.lines(vec![
        tool_end("c1", json!({})),
        tool_end("c2", json!({})),
        text("t1", "1.0", "auth.rs"),
    ]);
    assert_eq!(rows(&harness), ["Which file?"]);
}

/// Thinking for twelve seconds: one stop, and the CLI goes on with what it had queued.
#[test]
fn unread_for_six_seconds_stops_the_turn_once_and_the_cli_sends_it() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(5_900);
    assert!(aborts(&harness).is_empty());
    harness.advance(100);
    let stops = aborts(&harness);
    assert_eq!(stops.len(), 1);
    let note = stops[0]["note"].as_str().expect("a note for the model");
    assert!(note.contains("Answer it first, then go on"), "{note}");
    assert_eq!(stage(&harness), Some(QueuedStage::Interrupting));
    harness.lines(vec![
        turn_end("t1", "aborted"),
        turn_start("t2"),
        read("Change of plan"),
        step(),
        text("t2", "0.0", "Understood."),
    ]);
    assert_eq!(rows(&harness), ["Change of plan"]);
    assert!(harness.viewer().queue.is_empty());
    assert_eq!(notices(&harness), ["turn_stopped_for_person"]);
    harness.advance(60_000);
    assert_eq!(
        (
            entered(&harness).len(),
            enters(&harness),
            aborts(&harness).len()
        ),
        (1, 1, 1),
        "one prompt, one stop"
    );
    assert_eq!(state(&harness), ConversationState::Replying);
}

#[test]
fn the_session_files_word_is_enough() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.lines(vec![
        turn_end("t1", "aborted"),
        turn_start("t2"),
        event(
            json!({ "kind": "user_ref", "ref": "55555555-2222-4333-8444-555555555555", "text": "Change of plan" }),
        ),
    ]);
    assert_eq!(rows(&harness), ["Change of plan"]);
    harness.advance(10_000);
    assert_eq!(enters(&harness), 1);
}

#[test]
fn words_the_cli_gave_back_to_its_box_are_entered_as_they_stand() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.line(turn_end("t1", "aborted"));
    assert_eq!(state(&harness), ConversationState::Replying, "not idle yet");
    harness.advance(1_500);
    let look = harness.sent("fill_prompt").pop().expect("a look");
    assert_eq!(look["over"], "Change of plan");
    looked(&mut harness, None);
    assert_eq!(enters(&harness), 2, "Enter on what the box holds");
    harness.lines(vec![
        user("Change of plan"),
        turn_start("t2"),
        step(),
        text("t2", "0.0", "Understood."),
        turn_end("t2", "answer"),
    ]);
    assert_eq!(rows(&harness), ["Change of plan"]);
    assert!(harness.viewer().queue.is_empty());
    harness.advance(60_000);
    assert_eq!((enters(&harness), aborts(&harness).len()), (2, 1));
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn words_that_are_nowhere_are_typed_again_once() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(1_500);
    looked(&mut harness, Some("absent"));
    let before = harness.sent("fill_prompt").len();
    harness.advance(2_000);
    assert_eq!(
        harness.sent("fill_prompt").len(),
        before,
        "the CLI has longer"
    );
    harness.advance(500);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
    harness.lines(vec![user("Change of plan"), turn_start("t2")]);
    harness.advance(60_000);
    assert_eq!(rows(&harness), ["Change of plan"]);
    assert_eq!(enters(&harness), 2);
}

#[test]
fn a_turn_of_the_clis_own_meanwhile_takes_back_what_was_typed_again() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(1_500);
    looked(&mut harness, Some("absent"));
    harness.advance(2_500);
    // Typed again, and before its Enter the CLI starts the turn after all.
    let request_id = last_fill(&harness);
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id, "isFilled": true, "refusal": null }),
    ));
    harness.lines(vec![turn_start("t2"), read("Change of plan")]);
    harness.advance(10_000);
    assert_eq!(enters(&harness), 1, "never a second time");
    let cleared = harness
        .sent("fill_prompt")
        .pop()
        .expect("the box is cleared");
    assert_eq!(
        (cleared["text"].as_str(), cleared["over"].as_str()),
        (Some(" "), Some("Change of plan"))
    );
    assert!(harness.viewer().queue.is_empty());
}

#[test]
fn another_prompts_turn_is_not_taken_for_its_own() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    // A notification's turn starts, and the words are in the box.
    harness.lines(vec![
        turn_end("t1", "aborted"),
        turn_start("t2"),
        step(),
        text("t2", "0.0", "The build is done."),
    ]);
    assert!(rows(&harness).is_empty(), "nobody said it was read");
    looked(&mut harness, None);
    assert_eq!(enters(&harness), 2, "entered during that turn");
    harness.lines(vec![
        user("Change of plan"),
        read("Change of plan"),
        text("t2", "1.0", "Understood."),
    ]);
    assert_eq!(rows(&harness), ["Change of plan"]);
}

#[test]
fn still_in_the_cli_it_is_read_at_a_step_of_the_turn_that_started() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.lines(vec![
        turn_end("t1", "aborted"),
        turn_start("t2"),
        step(),
        text("t2", "0.0", "The build is done."),
    ]);
    looked(&mut harness, Some("absent"));
    assert!(rows(&harness).is_empty());
    harness.lines(vec![step(), text("t2", "1.0", "Understood.")]);
    assert_eq!(rows(&harness), ["Change of plan"]);
    harness.advance(60_000);
    assert_eq!((enters(&harness), aborts(&harness).len()), (1, 1));
}

#[test]
fn the_persons_own_draft_in_the_box_only_delays_it() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(1_500);
    looked(&mut harness, Some("draft"));
    assert_eq!(queue_texts(&harness), [("Change of plan".to_owned(), true)]);
    assert_eq!(enters(&harness), 1);
    harness.advance(5_000);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
    harness.line(user("Change of plan"));
    assert_eq!(rows(&harness), ["Change of plan"]);
}

#[test]
fn several_messages_climb_together_and_go_as_one_prompt() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(3_000);
    hand(&mut harness, "k2", "Use Postgres");
    assert_eq!(stages(&harness).len(), 2);
    harness.advance(3_000);
    assert_eq!(aborts(&harness).len(), 1);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(1_500);
    let look = harness.sent("fill_prompt").pop().expect("a look");
    assert_eq!(look["over"], "Change of plan\nUse Postgres");
    looked(&mut harness, None);
    assert_eq!(enters(&harness), 3);
    harness.lines(vec![user("Change of plan\nUse Postgres"), turn_start("t2")]);
    harness.advance(60_000);
    assert_eq!(rows(&harness), ["Change of plan\nUse Postgres"]);
    assert_eq!(aborts(&harness).len(), 1, "one stop for both");
}

/// However they come: each has its own Enter, and none waits for the plugin's other answers.
#[test]
fn messages_sent_before_the_first_is_entered_go_in_right_after_it() {
    let mut harness = working();
    for (key, words) in [("k1", "one"), ("k2", "two"), ("k3", "three")] {
        harness.send(key, words).ok();
    }
    assert_eq!(entered(&harness), ["one"]);
    let first = last_fill(&harness);
    filled(&mut harness, None);
    assert_eq!((enters(&harness), entered(&harness).len()), (1, 2));
    // A late answer to the first is nobody's.
    harness.line(event(json!({ "kind": "prompt_filled", "requestId": first,
        "isFilled": true, "refusal": null })));
    harness.advance(100);
    assert_eq!(enters(&harness), 1);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
    assert_eq!(entered(&harness), ["one", "two\n\nthree"]);
}

/// A plugin that never says it filled the box: the words are pasted, and the next go in.
#[test]
fn a_fill_nobody_answers_holds_up_the_next_message_for_five_seconds_only() {
    let mut harness = working();
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    harness.advance(5_000);
    harness.advance(100);
    assert_eq!((enters(&harness), entered(&harness).len()), (1, 2));
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
}

/// The plugin sees the box before the CLI saw the first one's Enter, which comes another way.
#[test]
fn the_message_before_still_in_the_box_delays_the_next_for_a_moment_only() {
    let mut harness = working();
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    filled(&mut harness, None);
    filled(&mut harness, Some("draft"));
    assert_eq!((enters(&harness), entered(&harness).len()), (1, 2));
    harness.advance(300);
    assert_eq!(entered(&harness), ["one", "two", "two"]);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
    assert!(notices(&harness).is_empty());
    harness.lines(vec![read("one"), read("two")]);
    // The person's own draft is said, as ever.
    harness.advance(2_000);
    harness.send("k3", "three").ok();
    filled(&mut harness, Some("draft"));
    assert_eq!(notices(&harness), ["submit_blocked"]);
    harness.advance(5_000);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 3);
}

#[test]
fn what_was_sent_as_a_turn_would_not_stop_goes_in_once_it_may_go_on() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.send("k2", "Use Postgres").ok();
    assert_eq!(entered(&harness), ["Change of plan"], "it is being stopped");
    harness.advance(5_000);
    harness.advance(5_000);
    assert_eq!(aborts(&harness).len(), 2);
    assert_eq!(entered(&harness), ["Change of plan", "Use Postgres"]);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
}

#[test]
fn two_messages_the_cli_sends_in_one_turn_are_two_rows() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    hand(&mut harness, "k2", "Use Postgres");
    harness.advance(6_000);
    harness.lines(vec![
        turn_end("t1", "aborted"),
        turn_start("t2"),
        read("Change of plan\nUse Postgres"),
    ]);
    assert_eq!(rows(&harness), ["Change of plan", "Use Postgres"]);
}

#[test]
fn the_same_words_twice_are_two_messages() {
    let mut harness = working();
    hand(&mut harness, "k1", "go on");
    hand(&mut harness, "k2", "go on");
    assert_eq!(stages(&harness).len(), 2);
    harness.lines(vec![step(), text("t1", "1.0", "Going on.")]);
    assert_eq!(rows(&harness), ["go on", "go on"]);
}

#[test]
fn the_clocks_stand_still_while_the_cli_compacts() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(2_000);
    harness.line(compact(true));
    assert_eq!(stage(&harness), Some(QueuedStage::Compacting));
    harness.advance(60_000);
    assert!(aborts(&harness).is_empty());
    harness.line(compact(false));
    assert_eq!(stage(&harness), Some(QueuedStage::Handed));
    harness.advance(3_900);
    assert!(aborts(&harness).is_empty());
    harness.advance(100);
    assert_eq!(aborts(&harness).len(), 1, "four seconds were left");
}

#[test]
fn a_compaction_that_failed_is_over_with_the_next_step() {
    let mut harness = working();
    harness.line(compact(true));
    hand(&mut harness, "k1", "Change of plan");
    assert!(harness.conversation.is_compacting());
    harness.lines(vec![step(), text("t1", "1.0", "Understood.")]);
    assert!(!harness.conversation.is_compacting());
    assert_eq!(rows(&harness), ["Change of plan"]);
}

#[test]
fn nothing_is_done_to_the_turn_while_a_card_waits() {
    let mut harness = working();
    harness.line(tool_start("c1", "Bash", json!({ "command": "make" })));
    hand(&mut harness, "k1", "Change of plan");
    harness.line(permission("7"));
    harness.advance(60_000);
    assert_eq!((presses(&harness), aborts(&harness).len()), (0, 0));
    // A message sent meanwhile waits for the answer.
    harness.send("k2", "And this").ok();
    assert_eq!(
        stages(&harness),
        [
            ("Change of plan".to_owned(), Some(QueuedStage::Handed)),
            ("And this".to_owned(), Some(QueuedStage::Waiting)),
        ]
    );
    harness.line(settled("7"));
    filled(&mut harness, None);
    harness.line(user("And this"));
    harness.advance(2_000);
    assert_eq!(presses(&harness), 1, "then on with the ladder");
}

#[test]
fn a_call_of_the_crews_own_is_not_cut_short() {
    let mut harness = working();
    harness.line(tool_start(
        "m1",
        "mcp__crew__merge",
        json!({ "tasks": ["t1"] }),
    ));
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(30_000);
    assert!(aborts(&harness).is_empty());
    harness.line(tool_end("m1", json!({})));
    harness.advance(5_900);
    assert!(aborts(&harness).is_empty(), "the next step reads it");
    harness.advance(100);
    assert_eq!(aborts(&harness).len(), 1, "once it ended, and no step came");
}

#[test]
fn a_step_that_may_read_it_has_a_while_to_say_something() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(5_000);
    harness.line(step());
    harness.advance(11_900);
    assert!(aborts(&harness).is_empty());
    harness.advance(100);
    assert_eq!(aborts(&harness).len(), 1);
}

#[test]
fn a_turn_that_would_not_stop_is_asked_once_more() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(6_000);
    harness.advance(5_000);
    assert_eq!(aborts(&harness).len(), 2);
    harness.advance(60_000);
    assert_eq!(aborts(&harness).len(), 2);
    assert_eq!(
        stage(&harness),
        Some(QueuedStage::Handed),
        "read at its next step"
    );
    harness.lines(vec![step(), text("t1", "1.0", "Understood.")]);
    assert_eq!(rows(&harness), ["Change of plan"]);
}

#[test]
fn a_turn_that_ends_by_itself_goes_on_with_it() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.lines(vec![
        turn_end("t1", "answer"),
        turn_start("t2"),
        read("Change of plan"),
        turn_end("t2", "answer"),
    ]);
    assert_eq!(rows(&harness), ["Change of plan"]);
    harness.advance(60_000);
    assert_eq!((enters(&harness), aborts(&harness).len()), (1, 0));
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn the_daemons_news_waits_behind_the_person() {
    let mut harness = working();
    harness.line(permission("7"));
    harness.next_step("n1", "[News] a task is done").ok();
    harness.send("k1", "Change of plan").ok();
    harness.line(settled("7"));
    assert_eq!(entered(&harness), ["Change of plan"]);
    filled(&mut harness, None);
    assert_eq!(
        entered(&harness),
        ["Change of plan", "[News] a task is done"]
    );
    filled(&mut harness, None);
    harness.lines(vec![user("Change of plan"), user("[News] a task is done")]);
    assert_eq!(
        stages(&harness).len(),
        1,
        "news is no message of the person's"
    );
    assert!(rows(&harness).is_empty());
    harness.lines(vec![step(), text("t1", "1.0", "Understood.")]);
    assert_eq!(rows(&harness), ["Change of plan", "[News] a task is done"]);
}

#[test]
fn news_alone_never_stops_a_turn() {
    let mut harness = working();
    harness.line(tool_start("c1", "Bash", json!({ "command": "make" })));
    harness.next_step("n1", "[News] a task is done").ok();
    filled(&mut harness, None);
    harness.line(user("[News] a task is done"));
    harness.advance(60_000);
    assert_eq!((presses(&harness), aborts(&harness).len()), (0, 0));
    assert_eq!(
        harness.conversation.untaken().len(),
        1,
        "not read, so not told"
    );
}

#[test]
fn a_phones_message_is_a_persons() {
    let mut harness = working();
    harness
        .command_from(
            ViewerKind::Phone,
            "k1",
            json!({ "kind": "send", "text": "From the bus", "images": [], "when": "queue" }),
            Vec::new(),
        )
        .ok();
    filled(&mut harness, None);
    harness.line(user("From the bus"));
    harness.advance(6_000);
    assert_eq!(aborts(&harness).len(), 1);
}

#[test]
fn send_now_stops_the_turn_at_once() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(1_000);
    harness
        .command_from(
            ViewerKind::Desktop,
            "s1",
            json!({ "kind": "stop" }),
            Vec::new(),
        )
        .ok();
    assert_eq!(aborts(&harness).len(), 1);
    assert!(aborts(&harness)[0]["note"].is_string());
    assert_eq!(stage(&harness), Some(QueuedStage::Interrupting));
    harness.lines(vec![
        turn_end("t1", "aborted"),
        turn_start("t2"),
        read("Change of plan"),
    ]);
    assert_eq!(rows(&harness), ["Change of plan"]);
}

#[test]
fn a_message_sent_now_is_the_next_prompt() {
    let mut harness = working();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": "Stop that", "images": [], "when": "now" }),
            Vec::new(),
        )
        .ok();
    assert_eq!(aborts(&harness).len(), 1);
    assert!(aborts(&harness)[0]["note"].is_string());
    harness.line(text("t1", "0.0", "still"));
    assert!(entered(&harness).is_empty(), "it waits for the stop");
    harness.line(turn_end("t1", "aborted"));
    assert_eq!(entered(&harness), ["Stop that"]);
    filled(&mut harness, None);
    harness.lines(vec![user("Stop that"), turn_start("t2")]);
    assert_eq!(rows(&harness), ["Stop that"]);
    harness.advance(60_000);
    assert_eq!((enters(&harness), aborts(&harness).len()), (1, 1));
}

#[test]
fn a_stop_without_a_message_says_nothing_to_the_model() {
    let mut harness = working();
    harness
        .command_from(
            ViewerKind::Desktop,
            "s1",
            json!({ "kind": "stop" }),
            Vec::new(),
        )
        .ok();
    assert_eq!(aborts(&harness), [json!({ "type": "abort" })]);
}

#[test]
fn what_was_not_read_is_kept_when_the_conversation_ends() {
    let mut harness = working();
    hand(&mut harness, "k1", "Change of plan");
    let whole: Vec<String> = harness
        .conversation
        .waiting()
        .into_iter()
        .map(|message| message.text)
        .collect();
    assert_eq!(whole, ["Change of plan"]);
    harness.fact(cm_chat::conversation::Fact::ProgramExited { is_failure: false });
    assert_eq!(harness.conversation.waiting().len(), 1);
    assert_eq!(queue_texts(&harness), [queued("Change of plan")]);
}

#[test]
fn a_message_while_nothing_runs_starts_a_turn_as_ever() {
    let mut harness = started(PersonMessages::AtOnce);
    harness.send("k1", "hello").ok();
    filled(&mut harness, None);
    harness.lines(vec![user("hello"), turn_start("t1"), step()]);
    assert_eq!(rows(&harness), ["hello"]);
    harness.advance(60_000);
    assert_eq!((enters(&harness), aborts(&harness).len()), (1, 0));
}

#[test]
fn a_call_the_cli_cannot_move_has_twelve_seconds_and_the_step_after_it_reads_the_message() {
    let mut harness = working();
    harness.line(tool_start("w1", "WebFetch", json!({ "url": "https://a" })));
    hand(&mut harness, "k1", "Change of plan");
    harness.advance(8_000);
    assert!(aborts(&harness).is_empty(), "its work would be lost");
    harness.line(tool_end("w1", json!({})));
    harness.advance(500);
    assert!(aborts(&harness).is_empty());
    harness.lines(vec![step(), text("t1", "1.0", "Understood.")]);
    assert_eq!(rows(&harness), ["Change of plan"]);
    harness.line(tool_start("w2", "WebFetch", json!({ "url": "https://b" })));
    hand(&mut harness, "k2", "And this");
    harness.advance(12_000);
    assert_eq!(aborts(&harness).len(), 1);
}
