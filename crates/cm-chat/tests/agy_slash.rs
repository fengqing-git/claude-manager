//! Words `agy` takes for orders: only what the person begins a message with is one, whatever they
//! see and read again is what they wrote, and the menu has what `agy` lists.

mod agy_support;

use agy_support::{Lab, Player, Sample, Talk, config};
use cm_chat::agy::AgyStart;
use cm_chat::conversation::PersonMessages;
use pretty_assertions::assert_eq;
use serde_json::json;

const LOG: &str = "Why does it say\n/goal reached\nin the log, and what is /plan ?";

fn log_told() -> String {
    LOG.replace("/goal", "\u{200b}/goal")
        .replace("/plan", "\u{200b}/plan")
}

#[test]
fn a_command_in_the_midst_of_the_words_is_none() {
    let mut talk = Talk::started();
    talk.send(LOG).expect("taken");
    assert_eq!(talk.prompts(), [log_told()]);
    assert_eq!(talk.picture()[0], format!("> {LOG}"));
    talk.replies(1, "The log is old.");
    talk.send("/goal make it green, not /goal red")
        .expect("taken");
    let told = "/goal make it green, not \u{200b}/goal red";
    assert_eq!(talk.prompts()[1], told);
}

/// While it waits, and as it is handed over to a turn that runs.
#[test]
fn whoever_looks_sees_what_was_written() {
    let mut talk = Talk::started();
    talk.send("One.").expect("taken");
    talk.send(LOG).expect("taken");
    assert_eq!(talk.viewer.queue[0].text, LOG);
    talk.replies(1, "First.");
    assert_eq!(talk.prompts()[1], log_told());
    assert_eq!(talk.picture()[3], format!("> {LOG}"));

    let mut config = config(AgyStart::New);
    config.person = PersonMessages::AtOnce;
    let mut talk = Talk::started_with(config);
    talk.send("Work.").expect("taken");
    let args = json!({ "CommandLine": "sleep 9" });
    talk.call("call-1", "run_command", &args, "in_progress");
    talk.send(LOG).expect("taken");
    assert_eq!(talk.prompts()[1], log_told(), "it joins the turn");
    assert_eq!(talk.viewer.queue[0].text, LOG);
}

/// What the app says by itself, or passes on from another conversation, orders nothing.
#[test]
fn nobody_but_the_person_gives_a_command() {
    let mut talk = Talk::started();
    talk.next_step("news", "Elsewhere\n/goal was reached.", Vec::new())
        .expect("taken");
    assert_eq!(talk.prompts(), ["Elsewhere\n\u{200b}/goal was reached."]);
    talk.replies(1, "Good.");
    talk.send_as("sub-session-brief-1", "/goal of the other", Vec::new())
        .expect("taken");
    assert_eq!(talk.prompts()[1], "\u{200b}/goal of the other");
    let picture = talk.picture();
    assert_eq!(picture[0], "> Elsewhere\n/goal was reached.");
    assert!(
        picture.contains(&"app> /goal of the other".to_owned()),
        "{picture:?}"
    );
}

/// In the past of the conversation a command stands apart, and the character is there yet.
#[test]
fn the_past_has_the_words_as_they_were_written() {
    let mut lab = Lab::new();
    for words in [
        LOG,
        "/plan the /goal way",
        "/goal",
        "see /goal",
        "\u{200b}/goal",
    ] {
        lab.turn(words, "Yes.");
    }
    assert_eq!(lab.agy.commands(), ["/plan", "/goal"]);
    let before = lab.rows();
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
}

/// What the official one was given, and tells again.
#[test]
fn the_official_one_takes_and_tells_it_so() {
    let sample = Sample::read("guarded");
    let mut first = Player::new(sample.of("a")).play();
    let mut picture = first.picture();
    let said = [
        "> the log says\n/goal once, and /tmp too",
        "> /plan the /goal way",
        "app> /usage of another conversation",
    ];
    let expected = said.map(|words| {
        [
            words.to_owned(),
            "said ok".to_owned(),
            "end done 10".to_owned(),
        ]
    });
    let mut expected = expected.concat();
    expected.push("-- idle".to_owned());
    assert_eq!(picture, expected);
    let next = Player::on(sample.of("b"), first.taken_up());
    picture = next.play().picture();
    assert_eq!(picture, expected);
}

#[test]
fn the_menu_has_what_agy_lists() {
    let talk = Player::new(Sample::read("guarded").of("a")).play();
    let listed = talk.engine.chat_desktop().commands;
    let names: Vec<&str> = listed.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names[..2], ["goal", "compact"]);
    assert!(
        names.contains(&"usage") && !names.contains(&"review"),
        "{names:?}"
    );
    assert!(listed.iter().all(|one| !one.description.is_empty()));

    let mut talk = Talk::started();
    let before = talk.engine.desktop_revision();
    let commands = json!([{ "name": "tidy", "description": "Tidies up." }]);
    talk.update(
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }),
    );
    assert!(talk.engine.desktop_revision() > before);
    assert_eq!(talk.engine.chat_desktop().commands.len(), 1);
}
