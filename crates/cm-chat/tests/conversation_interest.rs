//! What the conversation waits to read off the screen, so that the watcher runs only those
//! parsers: the footer while `claude` runs, and the rest only while something waits on them.

mod support;

use cm_chat::conversation::{Fact, Interest, Observation, ScreenFact, TerminalDialog};
use cm_chat_proto::ViewerKind;
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, event, image};

fn wants(harness: &Harness) -> Vec<ScreenFact> {
    let interest = harness.conversation.screen_interest();
    ScreenFact::ALL
        .into_iter()
        .filter(|fact| interest.contains(*fact))
        .collect()
}

const IDLE: [ScreenFact; 2] = [ScreenFact::Mode, ScreenFact::Ultracode];

#[test]
fn reads_nothing_before_claude_runs_and_after_the_conversation_ended() {
    let mut harness = Harness::new();
    assert_eq!(harness.conversation.screen_interest(), Interest::NONE);
    harness.line(support::ready());
    assert_eq!(wants(&harness), [ScreenFact::Mode], "claude starts");
    harness.line(support::hello());
    assert_eq!(wants(&harness), IDLE);
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert!(harness.conversation.screen_interest().is_empty());
}

#[test]
fn reads_the_confirmation_dialog_only_while_a_switch_watches_for_one_or_one_is_shown() {
    let mut harness = Harness::started();
    harness
        .command("k1", json!({ "kind": "setEffort", "level": "low" }))
        .ok();
    assert_eq!(
        wants(&harness),
        [ScreenFact::Mode, ScreenFact::Dialog, ScreenFact::Ultracode]
    );
    let request_id = harness.sent("switch_effort")[0]["requestId"].clone();
    harness.line(event(
        json!({ "kind": "effort", "requestId": request_id, "level": "low", "text": "" }),
    ));
    assert_eq!(wants(&harness), IDLE);
    let mut shown = Harness::started();
    shown
        .command("k1", json!({ "kind": "setModel", "model": "opus" }))
        .ok();
    let dialog = TerminalDialog {
        title: "Switch model?".to_owned(),
        options: Vec::new(),
    };
    shown.screen(Observation::Dialog(Some(dialog)));
    shown.advance(30_000);
    assert!(
        shown
            .conversation
            .screen_interest()
            .contains(ScreenFact::Dialog),
        "until the person closed it"
    );
    shown.screen(Observation::Dialog(None));
    assert_eq!(wants(&shown), IDLE);
}

#[test]
fn reads_the_model_menu_only_while_it_is_opened_to_be_read() {
    let mut config = support::config();
    config.is_resumed = false;
    let mut harness = Harness::with(config);
    harness.lines(vec![support::ready(), support::hello()]);
    assert_eq!(wants(&harness), IDLE);
    harness.advance(800);
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::ModelDialog)
    );
    harness.advance(100);
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::ModelDialog)
    );
    harness.screen(Observation::ModelDialog(Vec::new()));
    assert_eq!(wants(&harness), IDLE);
}

#[test]
fn reads_the_image_markers_once_a_path_is_pasted_and_counts_them_anew_for_each_message() {
    let mut harness = Harness::started();
    harness.screen(Observation::ImageMarkers(3));
    let photo = |harness: &mut Harness, key: &str| {
        harness
            .command_from(
                ViewerKind::Desktop,
                key,
                json!({ "kind": "send", "text": "see", "images": ["p"] }),
                vec![image("p")],
            )
            .ok();
    };
    photo(&mut harness, "k1");
    assert!(
        !harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::ImageMarkers),
        "the box may still show the message before"
    );
    harness.screen(Observation::ImageMarkers(1));
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::ImageMarkers)
    );
    assert!(
        harness.sent("fill_prompt").is_empty(),
        "markers seen before belong to another message"
    );
    harness.screen(Observation::ImageMarkers(1));
    assert_eq!(harness.sent("fill_prompt").len(), 1);
    assert!(
        !harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::ImageMarkers)
    );
}

#[test]
fn reads_fast_mode_only_while_it_is_switched_and_follows_a_successor() {
    let mut harness = Harness::started();
    harness
        .desktop_command("f1", json!({ "kind": "setFast", "isOn": true }))
        .ok();
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::Fast)
    );
    harness.line(support::turn_start("t"));
    harness.line(support::turn_end("t", "answer"));
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    assert!(
        harness
            .conversation
            .screen_interest()
            .contains(ScreenFact::Fast),
        "the same claude goes on"
    );
}
