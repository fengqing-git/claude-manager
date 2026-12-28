//! Typing a message into the terminal's box: images saved and their paths pasted until the CLI
//! shows them, words filled in by the plugin or else pasted (`composerSend.ts`,
//! `queue/waitingQueue.test.ts` of the desktop).

mod support;

use cm_chat::conversation::{Observation, PersonMessages, Request};
use cm_chat_proto::{ChatCommandResult, ConversationState, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::{
    ELSE, GONE, UNANSWERED_MS, entered, enters, filled, fills, free_for_picture, idle, kinds,
    queue_texts, queued, state,
};
use support::{Harness, assert_matches, event, image, turn_end, turn_start, user};

#[test]
fn types_a_message_with_images_alone_after_the_texts_ahead_of_it() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "text first").ok();
    let photo = harness.command_from(
        ViewerKind::Desktop,
        "k2",
        json!({ "kind": "send", "text": "see this", "images": ["p"] }),
        vec![image("p")],
    );
    assert_eq!(photo.ok(), Some(ChatCommandResult::Queued { position: 2 }));
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["text first"]);
    harness.lines(vec![
        user("text first"),
        turn_start("t2"),
        turn_end("t2", "answer"),
    ]);
    free_for_picture(&mut harness);
    assert!(matches!(harness.requests.last(), Some(Request::SaveImage { image }) if image == "p"));
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    assert!(
        harness
            .typed()
            .contains(&"\u{1b}[200~/cache/p.png\u{1b}[201~".to_owned())
    );
    harness.screen(Observation::ImageMarkers(1));
    let fills = harness.sent("fill_prompt");
    assert_eq!(fills[2]["text"], " see this ");
    assert_eq!(fills[2]["mode"], "append");
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
    assert!(harness.viewer().queue.is_empty());
    harness.line(event(
        json!({ "kind": "user", "text": "[Image #1] see this", "origin": "composer", "images": 1 }),
    ));
    assert_matches(
        harness.items().last().expect("a row"),
        json!({ "body": { "text": "see this", "images": [{ "id": "p" }], "fromQueue": true } }),
    );
}

#[test]
fn keeps_an_entry_whose_image_could_not_be_attached_first_failed_and_stops_there() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": "see this", "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    harness.send("k2", "after it").ok();
    harness.line(turn_end("t1", "answer"));
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_failed", "id": "p", "reason": "disk" }));
    assert_eq!(
        queue_texts(&harness),
        [("see this".to_owned(), true), queued("after it")]
    );
    assert_eq!(state(&harness), ConversationState::Idle);
    assert!(fills(&harness).is_empty());
    assert_eq!(saves(&harness), 1);
    // Sending again tries the image again.
    harness.send("k3", "one more").ok();
    free_for_picture(&mut harness);
    assert_eq!(saves(&harness), 2);
}

#[test]
fn takes_an_image_that_never_shows_as_failed() {
    let mut harness = Harness::started();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": "", "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.advance(25_000);
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "image_failed" } }),
    );
    assert_eq!(enters(&harness), 0);
}

/// A message with a picture the CLI never shows attached, which therefore failed.
fn failed_picture() -> Harness {
    let mut harness = Harness::started();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": "see this", "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.advance(25_000);
    harness
}

fn see_this(harness: &mut Harness, text: &str) {
    let action = json!({ "kind": "send", "text": text, "images": ["p"] });
    harness
        .command_from(ViewerKind::Desktop, "k1", action, vec![image("p")])
        .ok();
}

/// A picture is pasted, and what stands there would go along with it.
#[test]
fn a_picture_goes_in_beside_no_draft() {
    for text in ["see this", ""] {
        let mut harness = Harness::started();
        see_this(&mut harness, text);
        filled(&mut harness, ELSE);
        assert_eq!((saves(&harness), enters(&harness)), (0, 0));
        assert_eq!(queue_texts(&harness), [(text.to_owned(), true)]);
        assert_matches(
            harness.items().last().expect("a notice"),
            json!({ "body": { "code": "submit_blocked", "params": { "detail": "draft" } } }),
        );
        // Not even one that is nothing but a picture of the person's own.
        assert_ne!(cleared(&harness), [" "]);
    }
    let mut harness = idle(PersonMessages::NextStep);
    see_this(&mut harness, "see this");
    filled(&mut harness, ELSE);
    harness.advance(5_000);
    filled(&mut harness, GONE);
    assert_eq!(kinds(&harness), ["empty", "empty"]);
    assert_eq!(saves(&harness), 1, "once the box is free");
}

#[test]
fn the_cli_has_its_time_to_take_up_a_picture() {
    let mut harness = Harness::started();
    see_this(&mut harness, "see this");
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.advance(24_000);
    harness.screen(Observation::ImageMarkers(1));
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert!(harness.viewer().queue.is_empty());
}

/// What each `fill_prompt` clearing the box takes along with pictures.
fn cleared(harness: &Harness) -> Vec<String> {
    harness
        .sent("fill_prompt")
        .iter()
        .filter(|fill| fill["text"] == " " && fill["mode"] == "replace")
        .filter_map(|fill| fill["over"].as_str().map(str::to_owned))
        .collect()
}

fn saves(harness: &Harness) -> usize {
    harness
        .requests
        .iter()
        .filter(|request| matches!(request, Request::SaveImage { .. }))
        .count()
}

#[test]
fn clears_a_picture_that_did_not_go_in_and_looks_at_the_box_before_it_goes_again() {
    let mut harness = failed_picture();
    // At once, as pictures alone or as the path the CLI kept.
    assert_eq!(cleared(&harness), ["see this", " ", "/cache/p.png"]);
    harness.send("k2", "again").ok();
    // The CLI may have shown it since: the box first.
    assert_eq!(cleared(&harness), ["see this", " ", "/cache/p.png", " "]);
    assert_eq!(saves(&harness), 1);
    filled(&mut harness, None);
    assert_eq!(saves(&harness), 2);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
}

#[test]
fn clears_a_path_left_as_words_but_never_the_persons() {
    let mut harness = failed_picture();
    let entry = harness.viewer().queue[0].id.clone();
    harness
        .command("k2", json!({ "kind": "unqueue", "entry": entry }))
        .ok();
    harness.send("k3", "no picture now").ok();
    filled(&mut harness, Some("draft"));
    assert_eq!(
        cleared(&harness).last().map(String::as_str),
        Some("/cache/p.png")
    );
    // Words of the person's own are in the box: nothing is typed over them.
    filled(&mut harness, Some("draft"));
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "submit_blocked", "params": { "detail": "draft" } } }),
    );
    harness.send("k4", "and more").ok();
    filled(&mut harness, Some("absent"));
    assert_eq!(
        entered(&harness).last().expect("words"),
        "no picture now\n\nand more"
    );
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
}

#[test]
fn types_the_message_when_the_plugin_does_not_answer_about_the_box() {
    let mut harness = failed_picture();
    harness.send("k2", "again").ok();
    harness.advance(24_900);
    assert_eq!(saves(&harness), 1);
    harness.advance(100);
    assert_eq!(saves(&harness), 2);
}

#[test]
fn takes_words_that_open_with_a_path_for_words_and_not_for_a_command() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    assert_eq!(
        harness.send("k1", "/w/notes.md have a look").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    assert!(harness.typed().is_empty());
    harness.line(turn_end("t1", "answer"));
    let fills = harness.sent("fill_prompt");
    assert_eq!(fills.len(), 1);
    // The space keeps the CLI's own menu of commands closed, which would take the Enter.
    assert_eq!(fills[0]["text"], " /w/notes.md have a look ");
    filled(&mut harness, None);
    assert_eq!(harness.typed(), ["\r"]);
}

#[test]
fn keeps_a_command_whose_picture_could_not_be_attached() {
    let mut harness = Harness::started();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": "/review this", "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_failed", "id": "p", "reason": "disk" }));
    assert_eq!(queue_texts(&harness), [("/review this".to_owned(), true)]);
    assert_eq!(harness.viewer().queue[0].images.len(), 1);
    assert_eq!(enters(&harness), 0);
}

#[test]
fn never_joins_a_command_to_the_persons_own_words_in_the_box() {
    for is_working in [false, true] {
        let mut harness = Harness::started();
        if is_working {
            harness.line(turn_start("t1"));
        }
        harness.send("k1", "/compact").ok();
        filled(&mut harness, Some("draft"));
        assert!(harness.typed().is_empty(), "{is_working}");
        assert_matches(
            harness.items().last().expect("a notice"),
            json!({ "body": { "code": "submit_blocked", "params": { "detail": "draft" } } }),
        );
        assert_eq!(queue_texts(&harness), [("/compact".to_owned(), true)]);
    }
}

#[test]
fn a_command_the_box_turned_away_is_said_though_the_clock_was_set_back() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.lines(vec![user("one"), turn_start("t1")]);
    harness.line(turn_end("t1", "answer"));
    harness.now -= 3_600_000;
    harness.send("k2", "/compact").ok();
    // It is not the message before, given back.
    filled(&mut harness, ELSE);
    filled(&mut harness, ELSE);
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "submit_blocked", "params": { "detail": "draft" } } }),
    );
}

#[test]
fn a_command_right_behind_an_enter_the_cli_has_not_seen_goes_again_by_itself() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.send("k2", "/compact").ok();
    // The box still holds "one".
    filled(&mut harness, Some("draft"));
    assert!(harness.items().is_empty());
    harness.advance(300);
    assert_eq!(queue_texts(&harness), [queued("/compact")]);
    harness.lines(vec![
        user("one"),
        turn_start("t1"),
        turn_end("t1", "answer"),
    ]);
    assert_eq!(entered(&harness), ["one", "/compact", "/compact"]);
}

#[test]
fn a_command_turned_away_goes_again_only_when_the_person_sends_it() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.next_step("d1", "report").ok();
    filled(&mut harness, Some("draft"));
    harness.send("k1", "/compact").ok();
    filled(&mut harness, Some("draft"));
    // The report's next try is due.
    harness.advance(5000);
    assert_eq!(
        queue_texts(&harness),
        [("/compact".to_owned(), true), ("report".to_owned(), true)]
    );
}

#[test]
fn pastes_a_command_the_plugin_does_not_answer_for_but_not_into_a_dialog() {
    let mut harness = Harness::started();
    harness.send("k1", "/compact").ok();
    harness.advance(UNANSWERED_MS);
    assert_eq!(harness.typed(), ["\u{1b}[200~/compact\u{1b}[201~", "\r"]);
    let mut asked = Harness::started();
    asked.send("k1", "/compact").ok();
    asked.line(event(
        json!({ "kind": "attention", "reason": "permission", "message": "", "skipped": false }),
    ));
    asked.advance(UNANSWERED_MS);
    assert!(asked.typed().is_empty());
    assert_eq!(queue_texts(&asked), [("/compact".to_owned(), true)]);
}

#[test]
fn keeps_a_command_the_box_would_not_take() {
    let mut harness = failed_picture();
    let entry = harness.viewer().queue[0].id.clone();
    harness
        .command("k2", json!({ "kind": "unqueue", "entry": entry }))
        .ok();
    harness.send("k3", "/compact").ok();
    // The path, then words of the person's own.
    filled(&mut harness, Some("draft"));
    filled(&mut harness, Some("draft"));
    assert_eq!(queue_texts(&harness), [("/compact".to_owned(), true)]);
    assert_eq!(enters(&harness), 0);
}

#[test]
fn a_command_sent_again_starts_no_hand_over_of_its_own() {
    let mut harness = failed_picture();
    let entry = harness.viewer().queue[0].id.clone();
    harness
        .command("k2", json!({ "kind": "unqueue", "entry": entry }))
        .ok();
    harness.send("k3", "/compact").ok();
    filled(&mut harness, Some("draft"));
    filled(&mut harness, Some("draft"));
    retry(&mut harness, "r1");
    // The box is emptied first.
    filled(&mut harness, None);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert!(harness.viewer().queue.is_empty());
    assert_eq!(state(&harness), ConversationState::Idle);
}

fn retry(harness: &mut Harness, key: &str) {
    assert_eq!(
        harness.command(key, json!({ "kind": "retry" })).ok(),
        Some(ChatCommandResult::Done)
    );
}

#[test]
fn retry_sends_a_failed_picture_again_once_the_box_is_clear() {
    let mut harness = failed_picture();
    retry(&mut harness, "r1");
    // The CLI may have shown it since: the box first.
    assert_eq!(cleared(&harness), ["see this", " ", "/cache/p.png", " "]);
    assert_eq!(saves(&harness), 1);
    filled(&mut harness, None);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert!(harness.viewer().queue.is_empty());
}

#[test]
fn retry_of_words_alone_never_clears_what_the_person_put_in_the_box() {
    let mut harness = Harness::started();
    harness.send("k1", "check the login").ok();
    filled(&mut harness, Some("draft"));
    assert_eq!(
        queue_texts(&harness),
        [("check the login".to_owned(), true)]
    );
    retry(&mut harness, "r1");
    // A picture there may be one the person pasted: the words are refused, not it removed.
    assert!(cleared(&harness).is_empty());
    filled(&mut harness, Some("draft"));
    assert_eq!(
        queue_texts(&harness),
        [("check the login".to_owned(), true)]
    );
    retry(&mut harness, "r2");
    filled(&mut harness, None);
    assert_eq!(entered(&harness).last().expect("words"), "check the login");
    assert_eq!(enters(&harness), 1);
}

/// Nothing of ours went into the box: a picture alone there is the person's own.
#[test]
fn retry_of_a_picture_never_clears_one_the_person_put_in_the_box() {
    let mut harness = Harness::started();
    see_this(&mut harness, "see this");
    filled(&mut harness, ELSE);
    retry(&mut harness, "r1");
    assert_eq!(cleared(&harness), ["see this", "see this"]);
    filled(&mut harness, ELSE);
    assert_eq!((saves(&harness), enters(&harness)), (0, 0));
    assert_eq!(queue_texts(&harness), [("see this".to_owned(), true)]);
}

#[test]
fn retry_during_a_turn_sends_the_message_when_it_ends() {
    let mut harness = failed_picture();
    harness.line(turn_start("t1"));
    retry(&mut harness, "r1");
    assert_eq!(queue_texts(&harness), [queued("see this")]);
    assert_eq!(saves(&harness), 1);
    harness.line(turn_end("t1", "answer"));
    assert_eq!(cleared(&harness), ["see this", " ", "/cache/p.png", " "]);
    filled(&mut harness, None);
    assert_eq!(saves(&harness), 2);
}

#[test]
fn retry_leaves_alone_what_did_not_fail() {
    let mut harness = Harness::started();
    retry(&mut harness, "r1");
    harness.line(turn_start("t1"));
    harness.send("k1", "later").ok();
    retry(&mut harness, "r2");
    assert_eq!(queue_texts(&harness), [queued("later")]);
    assert!(harness.sent("fill_prompt").is_empty());
    assert!(harness.typed().is_empty());
}

#[test]
fn pastes_the_words_when_the_plugin_cannot_fill_the_box() {
    let mut harness = Harness::started();
    harness.send("k1", "then read @src/auth.rs").ok();
    harness.advance(UNANSWERED_MS);
    assert_eq!(
        harness.typed(),
        ["\u{1b}[200~then read @src/auth.rs \u{1b}[201~", "\r"]
    );
}

#[test]
fn keeps_a_batch_the_terminals_box_would_not_take_first_failed_and_stops_there() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "see @README.md").ok();
    harness.send("k2", "and this").ok();
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, Some("dialog"));
    assert_eq!(
        queue_texts(&harness),
        [("see @README.md".to_owned(), true), queued("and this")]
    );
    assert!(harness.typed().is_empty());
    // Nothing the conversation knows holds the keys: a menu of the CLI's own does.
    assert_eq!(state(&harness), ConversationState::NeedsAnswer);
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "submit_blocked", "params": { "detail": "dialog" } } }),
    );
}
