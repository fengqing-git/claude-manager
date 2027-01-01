//! What breaks under a conversation: the way to its program, the program, the keeper, and this
//! app's own runner.

use std::ffi::OsStr;
use std::time::Duration;

use cm_proto::chat::ConversationState;
use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use tokio::time::sleep;

use super::rig::{Rig, Talk, comes_to, config, new, words};
use crate::chat::runner::config::SavedMessage;
use crate::chat::runners::LaunchStart;

const HELD: &str = "agy: Working on it.…";

fn no_answer() -> ApiError {
    ApiError::new(ErrorCode::GuestUnreachable, "no answer")
}

#[tokio::test(start_paused = true)]
async fn a_way_that_breaks_in_a_turn_is_opened_again_and_nothing_goes_twice() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "ask first").await;
    talk.has("asks").await;
    for _ in 0..3 {
        rig.linux.break_ways();
        sleep(Duration::from_secs(60)).await;
    }
    // The card still stands: the program never heard of it.
    talk.decide("k2", cm_proto::chat::PermissionDecision::Allow, None)
        .await;
    talk.after(1).await;
    assert_eq!(rig.linux.prompts(), ["ask first"]);
    assert_eq!(rig.linux.wants(), ["new", "join", "join", "join"]);
    assert_eq!(rig.linux.running(), 1);
}

/// It never got there as the way broke, so it goes over the next one.
#[tokio::test(start_paused = true)]
async fn what_is_said_while_no_way_is_there_goes_over_the_next() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    for _ in 0..3 {
        rig.opener.refuse_next(no_answer());
    }
    rig.linux.break_ways();
    talk.say("k2", "are you there").await;
    talk.after(2).await;
    assert_eq!(rig.linux.prompts(), ["hello", "are you there"]);
    assert_eq!(rig.linux.wants(), ["new", "join"]);
}

/// Its program here would write over what somebody's own wrote in a terminal, and never knew of it.
#[tokio::test(start_paused = true)]
async fn what_another_program_wrote_is_read_before_anything_is_said() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    rig.linux
        .write_beside(&session, "from a terminal", "So it is.");
    talk.say("k2", "again").await;
    talk.has("agy: You said: again").await;
    talk.say("k3", "and now").await;
    talk.has("agy: You said: and now").await;
    assert_eq!(rig.linux.prompts(), ["hello", "again", "and now"]);
    assert_eq!(
        rig.linux.wants(),
        ["new", "new"],
        "it was opened again once"
    );
}

#[tokio::test(start_paused = true)]
async fn however_often_somebody_writes_in_a_terminal_between_it_goes_on() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    for text in ["two", "three", "four"] {
        rig.linux
            .write_beside(&session, "from a terminal", "So it is.");
        talk.say(text, text).await;
        talk.has(&format!("agy: You said: {text}")).await;
        sleep(Duration::from_secs(60)).await;
    }
    assert_eq!(rig.linux.prompts(), ["hello", "two", "three", "four"]);
    assert_eq!(rig.linux.wants(), ["new"; 4]);
}

/// The program took nothing of it, so what was said elsewhere in the same words is not it.
#[tokio::test(start_paused = true)]
async fn what_was_said_in_a_terminal_in_the_same_words_stands_before_it() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    rig.linux.write_beside(&session, "go on", "I did, there.");
    talk.say("k2", "go on").await;
    let words = talk.has("agy: You said: go on").await;
    let said = words.iter().filter(|line| !line.starts_with("end: "));
    assert_eq!(
        said.collect::<Vec<_>>(),
        [
            "person: hello",
            "agy: You said: hello",
            "notice: agy_written_beside",
            "person: go on",
            "agy: I did, there.",
            "person: go on",
            "agy: You said: go on",
        ]
    );
    assert_eq!(rig.linux.prompts(), ["hello", "go on"]);
}

/// Nobody goes on with a turn that broke off, or the same command might run twice.
#[tokio::test(start_paused = true)]
async fn a_turn_whose_program_was_killed_is_not_begun_again() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has(HELD).await;
    rig.linux.kill();
    talk.after(1).await;
    sleep(Duration::from_secs(600)).await;
    assert_eq!(rig.linux.prompts(), ["hold on"]);
    assert_eq!(talk.now().status.state, ConversationState::Idle);
    assert_eq!(rig.linux.running(), 0, "nothing needs one");
    talk.say("k2", "hello").await;
    talk.has("agy: You said: hello").await;
    assert_eq!(rig.linux.wants(), ["new", "new"]);
    assert_eq!(rig.linux.asked("session/load").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_waited_goes_on_with_the_next_program() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has(HELD).await;
    talk.say("k2", "hello").await;
    rig.linux.kill();
    talk.has("agy: You said: hello").await;
    assert_eq!(rig.linux.prompts(), ["hold on", "hello"]);
    assert_eq!(rig.linux.running(), 1);
}

/// Its keeper was killed too, so nobody says that it is gone but the next that asks for it.
#[tokio::test(start_paused = true)]
async fn one_whose_keeper_is_gone_starts_another_program() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    rig.linux.kill_keepers();
    sleep(Duration::from_secs(60)).await;
    talk.say("k2", "are you there").await;
    talk.after(2).await;
    assert_eq!(rig.linux.prompts(), ["hello", "are you there"]);
}

/// A message that has the program end each time does not go for ever.
#[tokio::test(start_paused = true)]
async fn a_message_that_crashes_the_program_waits_for_the_person_in_the_end() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "crash now").await;
    sleep(Duration::from_secs(3600)).await;
    let tries = rig.linux.prompts().len();
    assert!((1..=3).contains(&tries), "{tries}");
    assert!(talk.now().ended.is_none(), "the conversation is not lost");
    talk.say("k2", "hello").await;
    talk.has("agy: You said: hello").await;
}

/// The daemon ended just after it gave a message to the program, and had not written that down.
#[tokio::test(start_paused = true)]
async fn what_was_given_as_the_daemon_ended_does_not_go_again() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has(HELD).await;
    let session = talk.now().chat.session;
    talk.runner.give_way().await;
    talk.runner.finished().await;
    let mut kept = config(LaunchStart::Resume { session });
    let waits = |key: &str, text: &str| SavedMessage {
        key: key.to_owned(),
        text: text.to_owned(),
        images: Vec::new(),
        is_held: false,
        is_handed: false,
        in_vain: 0,
    };
    kept.queue = vec![waits("k1", "hold on"), waits("k2", "hello")];
    let again = rig.start(kept);
    again.has("agy: You said: hello").await;
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.linux.prompts(), ["hold on", "hello"]);
}

/// `agy` tells nothing of a step that it was stopped in, and all of it was on the screen: it stays
/// there, and in what is kept, whoever goes on.
#[tokio::test(start_paused = true)]
async fn what_was_said_until_a_stop_stays() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has(HELD).await;
    talk.stop("k2").await;
    let mut all = talk.after(1).await;
    let half = "agy: Working on it.".to_owned();
    assert_eq!(all.iter().filter(|line| **line == half).count(), 1);
    let session = talk.now().chat.session;

    // In a terminal, and back.
    rig.linux
        .write_beside(&session, "from a terminal", "So it is.");
    talk.say("k3", "again").await;
    talk.has("agy: You said: again").await;
    let is_whole = |past: Vec<String>, all: &[String]| {
        let past: Vec<&String> = past.iter().collect();
        assert_eq!(past, all.iter().collect::<Vec<_>>());
    };
    talk.runner.close().await;
    talk.runner.finished().await;
    for (key, words) in [("k4", "once more"), ("k5", "and again")] {
        let next = rig.start(config(LaunchStart::Resume {
            session: session.clone(),
        }));
        next.is_open().await;
        let shown = words_of(&next).await;
        assert_eq!(shown[..all.len()], all, "it is where it was");
        assert_eq!(shown.iter().filter(|line| **line == half).count(), 1);
        is_whole(rig.past(&session), &shown);
        next.say(key, words).await;
        next.has(&format!("agy: You said: {words}")).await;
        all = words_of(&next).await;
        next.runner.close().await;
        next.runner.finished().await;
        is_whole(rig.past(&session), &all);
    }
}

/// Nobody was there any more to hear how the turn ended, or to write that down.
#[tokio::test(start_paused = true)]
async fn what_was_said_until_the_daemon_was_killed_is_kept() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has(HELD).await;
    let session = talk.now().chat.session;
    comes_to(|| rig.files(&session).contains_key(OsStr::new("saying.jsonl"))).await;
    let files = rig.files(&session);
    talk.runner.close().await;
    talk.runner.finished().await;
    rig.linux.end_programs();
    rig.put_files(&session, files);

    let expected = [
        "person: hold on",
        "agy: Working on it.",
        "notice: turn_interrupted",
        "end: Stopped",
    ];
    for _ in 0..2 {
        let next = rig.start(config(LaunchStart::Resume {
            session: session.clone(),
        }));
        next.is_open().await;
        assert_eq!(words_of(&next).await, expected);
        assert_eq!(rig.past(&session), expected);
        next.runner.close().await;
        next.runner.finished().await;
    }
    let last = rig.start(config(LaunchStart::Resume {
        session: session.clone(),
    }));
    last.say("k2", "hello").await;
    let words = last.after(2).await;
    assert_eq!(words[..4], expected);
    comes_to(|| !rig.files(&session).contains_key(OsStr::new("saying.jsonl"))).await;
    last.runner.close().await;
    last.runner.finished().await;
    // What was written down of the message itself has it by now.
    let next = rig.start(config(LaunchStart::Resume {
        session: session.clone(),
    }));
    next.is_open().await;
    assert_eq!(words_of(&next).await[..4], expected);
    assert_eq!(rig.past(&session)[..4], expected);
}

async fn words_of(talk: &Talk) -> Vec<String> {
    words(&talk.snapshot().await)
}

/// The service looks at once, for those the account's links know of already.
#[tokio::test(start_paused = true)]
async fn one_taken_up_again_names_those_it_came_from_from_the_start() {
    const EARLIER: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let rig = Rig::new();
    let mut config = config(LaunchStart::Resume {
        session: "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b".to_owned(),
    });
    config.chain = vec![EARLIER.to_owned()];
    let talk = rig.start(config);
    let chain = talk.now().chain.into_iter().map(|chat| chat.session);
    assert_eq!(chain.collect::<Vec<_>>(), [EARLIER]);
    talk.runner.close().await;
}

/// The way broke as `agy` named the conversation: another program must find out by that name whose
/// keeper it is.
#[tokio::test(start_paused = true)]
async fn the_keeper_hears_the_name_again_over_the_next_way() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let named = || rig.linux.told("session").len();
    let before = named();
    rig.linux.break_ways();
    comes_to(|| rig.linux.wants().last().is_some_and(|want| want == "join")).await;
    comes_to(|| named() > before).await;
    let last = rig.linux.told("session").pop().unwrap();
    assert_eq!(last["id"], talk.now().chat.session);
}

/// The runner itself fell over: the next one goes on from what was kept.
#[cfg(all(feature = "fake", unix))]
#[tokio::test(start_paused = true)]
async fn a_runner_that_panicked_is_built_again() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let session = talk.now().chat.session;
    talk.runner
        .fault(crate::chat::probe::ChatFault::Panic)
        .await;
    comes_to(|| rig.linux.wants().len() >= 2).await;
    talk.is_open().await;
    assert_eq!(talk.now().chat.session, session);
    talk.say("k2", "again").await;
    talk.after(2).await;
    assert_eq!(rig.linux.prompts(), ["hello", "again"]);
    assert_eq!(rig.linux.running(), 1);
}
