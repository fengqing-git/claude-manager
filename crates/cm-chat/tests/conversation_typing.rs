//! Typing a message into the terminal's box: images saved and their paths pasted until the CLI
//! shows them, words filled in by the plugin or else pasted (`composerSend.ts`,
//! `queue/waitingQueue.test.ts` of the desktop).

mod support;

use cm_chat::conversation::{Observation, Request};
use cm_chat_proto::{ChatCommandResult, ConversationState, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::{entered, enters, filled, queue_texts, queued, state};
use support::{Harness, assert_matches, event, image, turn_end, turn_start};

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
    harness.lines(vec![turn_start("t2"), turn_end("t2", "answer")]);
    assert!(matches!(harness.requests.last(), Some(Request::SaveImage { image }) if image == "p"));
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    assert!(
        harness
            .typed()
            .contains(&"\u{1b}[200~/cache/p.png\u{1b}[201~".to_owned())
    );
    harness.screen(Observation::ImageMarkers(1));
    let fills = harness.sent("fill_prompt");
    assert_eq!(fills[1]["text"], " see this ");
    assert_eq!(fills[1]["mode"], "append");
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
    harness.line(json!({ "type": "image_failed", "id": "p", "reason": "disk" }));
    assert_eq!(
        queue_texts(&harness),
        [("see this".to_owned(), true), queued("after it")]
    );
    assert_eq!(state(&harness), ConversationState::Idle);
    assert!(entered(&harness).is_empty());
    let saves = |harness: &Harness| {
        harness
            .requests
            .iter()
            .filter(|request| matches!(request, Request::SaveImage { .. }))
            .count()
    };
    assert_eq!(saves(&harness), 1);
    // Sending again tries the image again.
    harness.send("k3", "one more").ok();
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
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.advance(4000);
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "image_failed" } }),
    );
    assert_eq!(enters(&harness), 0);
}

#[test]
fn pastes_the_words_when_the_plugin_cannot_fill_the_box() {
    let mut harness = Harness::started();
    harness.send("k1", "then read @src/auth.rs").ok();
    harness.advance(5000);
    harness.advance(100);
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
