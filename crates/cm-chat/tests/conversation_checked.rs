//! A phone's command, checked by the daemon against where the conversation stood, is carried out
//! only while it still stands so: checking and carrying out are one step of the conversation's,
//! so that a switch made at the computer in between turns the command away.

mod support;

use cm_chat::conversation::{Checked, CommandRefused, Observation};
use cm_chat_proto::{CardAsk, ChatCommandResult, ItemBody, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, turn_start};

fn send() -> Value {
    json!({ "kind": "send", "text": "go on" })
}

fn allow(card: &str) -> Value {
    json!({ "kind": "answer", "card": card, "answer": { "kind": "permission", "decision": "allow" } })
}

fn bash(id: &str, command: &str) -> Value {
    json!({ "type": "permission", "id": id, "kind": "permission", "tool": "Bash",
        "input": { "command": command }, "canRemember": false })
}

fn in_mode(mode: PermissionModeId) -> Checked {
    Checked {
        mode: Some(mode),
        switching_to: None,
        card: None,
    }
}

fn ask_of(harness: &Harness, card: &str) -> CardAsk {
    let item = harness
        .items()
        .into_iter()
        .find(|item| item.id == card)
        .expect("the card");
    match item.body {
        ItemBody::Card(card) => card.ask,
        other => panic!("not a card: {other:?}"),
    }
}

#[test]
fn a_command_checked_in_one_mode_is_turned_away_once_the_conversation_is_in_another() {
    let mut harness = Harness::started();
    assert!(
        harness
            .command_checked("k1", send(), in_mode(PermissionModeId::Default))
            .is_ok()
    );
    // At the computer, after the phone's check and before its message: full access.
    harness.screen(Observation::Mode(Some(PermissionModeId::Bypass)));
    let typed = harness.typed().len();
    assert!(matches!(
        harness.command_checked("k2", send(), in_mode(PermissionModeId::Default)),
        Err(CommandRefused::ModeChanged)
    ));
    assert_eq!(harness.typed().len(), typed, "nothing reached the terminal");
    // Checked again as it stands, it is the checker's to let it through or not.
    assert!(
        harness
            .command_checked("k2", send(), in_mode(PermissionModeId::Bypass))
            .is_ok()
    );
    // The desktop's own commands are checked by nobody outside: they go on as before.
    assert!(harness.send("k3", "from the desktop").is_ok());
}

#[test]
fn an_answer_lands_only_on_the_card_it_was_checked_against() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), bash("1", "git status")]);
    let shown = ask_of(&harness, "request-1");
    let other = CardAsk::Permission {
        tool: "Bash".to_owned(),
        subject: "rm -rf build".to_owned(),
        description: None,
        options: Vec::new(),
        detail: Some("rm -rf build".to_owned()),
        detail_total: None,
    };
    let checked = |card: CardAsk| Checked {
        card: Some(card),
        ..in_mode(PermissionModeId::Default)
    };
    assert!(matches!(
        harness.command_checked("a1", allow("request-1"), checked(other)),
        Err(CommandRefused::CardChanged)
    ));
    assert!(matches!(
        harness.command_checked("a2", allow("request-1"), checked(shown.clone())),
        Ok(ChatCommandResult::Done)
    ));
    // Answered already, it says so whatever the check saw.
    assert!(matches!(
        harness.command_checked("a3", allow("request-1"), checked(shown)),
        Ok(ChatCommandResult::AlreadyAnswered { .. })
    ));
}

#[test]
fn a_switch_under_way_is_part_of_where_the_conversation_stands() {
    let mut harness = Harness::started();
    // The footer read, a switch walks the CLI's cycle and is under way until it shows the mode.
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert!(
        harness
            .command("m1", json!({ "kind": "setMode", "mode": "acceptEdits" }))
            .is_ok()
    );
    let under_way = Checked {
        switching_to: Some(PermissionModeId::AcceptEdits),
        ..in_mode(PermissionModeId::Default)
    };
    assert!(matches!(
        harness.command_checked("k1", send(), in_mode(PermissionModeId::Default)),
        Err(CommandRefused::ModeChanged)
    ));
    assert!(harness.command_checked("k2", send(), under_way).is_ok());
}
