//! Fewer programs than conversations: which one makes room, and which never does.

use std::time::Duration;

use cm_proto::chat::{ChatAction, ChatSnapshot, ConversationState, PermissionDecision, SendWhen};
use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use tokio::time::sleep;

use super::asking::{answer, files};
use super::rig::{Rig, Talk, comes_to, config, new};
use super::talk::png;
use crate::chat::runners::LaunchStart;

#[tokio::test(start_paused = true)]
async fn the_one_idle_the_longest_makes_room_and_comes_back_by_itself() {
    let rig = Rig::new();
    let first = rig.talked().await;
    sleep(Duration::from_secs(5)).await;
    let second = rig.talked().await;
    sleep(Duration::from_secs(5)).await;
    let third = rig.talked().await;
    assert_eq!(rig.linux.running(), 2);
    assert_eq!(rig.linux.ended(), ["run-1"]);
    assert!(first.now().ended.is_none());
    assert_eq!(first.now().status.state, ConversationState::Idle);
    assert!(first.now().is_linked, "it goes on with the next message");

    first.say("k2", "still there?").await;
    let words = first.after(2).await;
    assert_eq!(
        words[..3],
        ["person: hello", "agy: You said: hello", "end: Done"]
    );
    assert_eq!(rig.linux.running(), 2);
    assert_eq!(rig.linux.ended().len(), 2);
    // None of the others heard anything of that.
    for other in [&second, &third] {
        assert_eq!(other.after(1).await.len(), 3);
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_works_or_asks_or_left_something_running_never_does() {
    let rig = Rig::new();
    let cases = [("behind it", 1), ("hold on", 0), ("ask first", 0)];
    for (words, behind) in cases {
        let talk = rig.start(new());
        talk.say("k1", words).await;
        comes_to(|| rig.linux.prompts().last().is_some_and(|last| last == words)).await;
        // A turn that only what goes on in the background holds up is over soon.
        sleep(Duration::from_secs(30)).await;
        assert_eq!(rig.linux.behind(), behind);
        rig.accounts.have_limit(1);
        let other = rig.start(new());
        let status = other.until(|status| status.ended.is_some()).await;
        assert_eq!(status.refused, Some(ErrorCode::ChatLimitReached), "{words}");
        assert_eq!(rig.linux.ended().len(), 0);
        assert!(talk.now().ended.is_none());
        rig.accounts.have_limit(2);
        talk.runner.close().await;
        talk.runner.finished().await;
        assert_eq!(rig.linux.running(), 0);
        rig.linux.forget_ended();
    }
}

/// The one that stopped its server may make room again.
#[tokio::test(start_paused = true)]
async fn one_whose_background_command_was_stopped_makes_room() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = rig.start(new());
    talk.say("k1", "behind it").await;
    talk.has("agy: The server runs.").await;
    sleep(Duration::from_secs(30)).await;
    assert_eq!(talk.now().status.state, ConversationState::Idle);
    assert_eq!(rig.linux.behind(), 1);
    rig.linux.kill();
    sleep(Duration::from_secs(5)).await;
    let other = rig.talked().await;
    assert!(other.now().ended.is_none());
}

/// As the app starts again with the tabs it had: each comes up, one after the other.
#[tokio::test(start_paused = true)]
async fn many_that_are_opened_at_once_all_come_up() {
    let rig = Rig::new();
    let talks: Vec<_> = (0..5).map(|_| rig.start(new())).collect();
    for talk in &talks {
        talk.is_open().await;
        assert!(rig.linux.running() <= 2);
    }
    for talk in &talks {
        talk.say("k1", "hello").await;
        talk.after(1).await;
    }
    assert!(talks.iter().all(|talk| talk.now().ended.is_none()));
}

/// One that works is closed, and another opened in its place.
#[tokio::test(start_paused = true)]
async fn one_that_is_being_closed_is_waited_for() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has("agy: Working on it.…").await;
    let closing = {
        let runner = std::sync::Arc::clone(&talk.runner);
        tokio::spawn(async move { runner.close().await })
    };
    sleep(Duration::from_millis(1)).await;
    let other = rig.talked().await;
    assert!(other.now().ended.is_none());
    closing.await.unwrap();
}

/// Two are opened at once with room for one.
#[tokio::test(start_paused = true)]
async fn they_take_turns_where_only_one_may_run() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let first = rig.talked().await;
    let second = rig.talked().await;
    for turn in 2..5 {
        for talk in [&first, &second] {
            talk.say(&format!("k{turn}"), "hello").await;
            talk.after(turn).await;
            assert_eq!(rig.linux.running(), 1);
        }
    }
}

/// Another key, or somebody else: the program still works as whoever it was.
#[tokio::test(start_paused = true)]
async fn a_program_of_before_a_sign_in_goes_on_only_until_it_has_nothing_to_do() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has("agy: Working on it.…").await;
    rig.accounts.sign_in_anew(rig.account);
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.linux.ended().len(), 0, "a turn runs");
    talk.stop("k2").await;
    talk.after(1).await;
    comes_to(|| rig.linux.ended().len() == 1).await;
    talk.say("k3", "hello").await;
    talk.after(2).await;
    assert_eq!(rig.linux.wants(), ["new", "new"]);
}

/// One program at a time, which works for another conversation; what `talk` had is over.
async fn with_no_place(rig: &Rig) -> (Talk, Talk) {
    rig.accounts.have_limit(1);
    let talk = rig.talked().await;
    let other = rig.start(new());
    other.say("k1", "hold on").await;
    other.has("agy: Working on it.…").await;
    assert_eq!(rig.linux.ended(), ["run-1"]);
    (talk, other)
}

#[tokio::test(start_paused = true)]
async fn what_is_said_while_every_place_is_needed_waits_for_one() {
    let rig = Rig::new();
    let (talk, other) = with_no_place(&rig).await;
    // With a picture each goes alone.
    talk.say_with("k2", "two", vec![png("k2")]).await;
    talk.say_with("k3", "three", vec![png("k3")]).await;
    comes_to(|| talk.waits_for_place()).await;
    sleep(Duration::from_secs(3600)).await;
    assert!(talk.waits_for_place() && talk.now().ended.is_none());
    assert_eq!(rig.linux.prompts(), ["hello", "hold on"]);
    // What is only asked needs no place.
    let mut answers = talk.runner.ask(files()).await.unwrap();
    assert!(answer(&mut answers).await.is_some());
    // A host whose messages wait is not one that nobody needs.
    talk.host().end_idle(Duration::from_secs(60));
    assert!(talk.host().is_steady());

    other.stop("k2").await;
    talk.after(3).await;
    assert!(!talk.waits_for_place());
    assert_eq!(rig.linux.prompts(), ["hello", "hold on", "two", "three"]);
    assert!(other.now().ended.is_none(), "it made room");
}

#[tokio::test(start_paused = true)]
async fn those_that_wait_for_a_place_get_it_in_turn_and_whoever_comes_later_does_not() {
    let rig = Rig::new();
    let (second, other) = with_no_place(&rig).await;
    rig.accounts.have_limit(2);
    let first = rig.talked().await;
    let third = rig.start(new());
    third.say("k1", "ask first").await;
    comes_to(|| rig.linux.prompts().len() == 4).await;
    first.say("k2", "first").await;
    comes_to(|| first.waits_for_place()).await;
    second.say("k2", "second").await;
    comes_to(|| second.waits_for_place()).await;
    let new_one = rig.start(new());
    let status = new_one.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::ChatLimitReached));

    other.stop("k2").await;
    first.after(2).await;
    second.after(2).await;
    assert_eq!(rig.linux.prompts()[4..], ["first", "second"]);
    assert!(third.now().ended.is_none());
}

/// The daemon was started again meanwhile, or somebody opens it from the list.
#[tokio::test(start_paused = true)]
async fn one_that_was_open_before_waits_for_its_place_as_well() {
    for says_something in [false, true] {
        let rig = Rig::new();
        let (talk, other) = with_no_place(&rig).await;
        let session = talk.now().chat.session;
        talk.runner.close().await;
        talk.runner.finished().await;
        let again = rig.start(config(LaunchStart::Resume { session }));
        comes_to(|| again.waits_for_place()).await;
        if says_something {
            again.say("k2", "and now").await;
        }
        sleep(Duration::from_secs(3600)).await;
        assert!(again.waits_for_place() && again.now().ended.is_none());
        assert_eq!(rig.linux.prompts(), ["hello", "hold on"]);

        other.stop("k2").await;
        let said = again.has("agy: You said: hello").await;
        assert_eq!(said[0], "person: hello");
        assert!(!again.waits_for_place());
        if !says_something {
            again.say("k2", "and now").await;
        }
        again.has("agy: You said: and now").await;
        assert_eq!(rig.linux.prompts(), ["hello", "hold on", "and now"]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_higher_limit_is_a_place_too() {
    let rig = Rig::new();
    let (talk, _other) = with_no_place(&rig).await;
    talk.say("k2", "hello").await;
    comes_to(|| talk.waits_for_place()).await;
    rig.accounts.have_limit(2);
    rig.accounts.show_sign_in(rig.account, false);
    talk.after(2).await;
    assert_eq!(rig.linux.running(), 2);
}

#[tokio::test(start_paused = true)]
async fn one_that_has_nothing_more_to_say_gives_up_its_turn() {
    let rig = Rig::new();
    let (talk, other) = with_no_place(&rig).await;
    talk.say("k2", "hello").await;
    comes_to(|| talk.waits_for_place()).await;
    let queued = |chat: &ChatSnapshot| Some(chat.queue.first()?.id.clone());
    let taken_back = ChatAction::Unqueue {
        entry: talk.shows(queued).await,
        is_back_to_box: false,
    };
    talk.act("k3", taken_back, Vec::new()).await.unwrap();
    comes_to(|| !talk.waits_for_place()).await;
    other.stop("k2").await;
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.linux.ended(), ["run-1"], "nobody wants its place");

    // One that is let go while it waits is through at once.
    other.say("k3", "hold on").await;
    comes_to(|| rig.linux.prompts().len() == 3).await;
    talk.say("k4", "hello").await;
    comes_to(|| talk.waits_for_place()).await;
    talk.runner.close().await;
    talk.runner.finished().await;
    assert_eq!(rig.linux.prompts().len(), 3);
}

/// Whoever was signed in before does not pay for it.
#[tokio::test(start_paused = true)]
async fn what_waits_goes_to_a_program_of_whoever_is_signed_in_by_then() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "ask first").await;
    comes_to(|| rig.linux.prompts().len() == 1).await;
    for (key, text) in [("k2", "two"), ("k3", "three")] {
        talk.say_with(key, text, vec![png(key)]).await;
    }
    rig.accounts.sign_in_anew(rig.account);
    talk.decide("k4", PermissionDecision::Allow, None).await;
    let words = talk.after(3).await;
    assert_eq!(rig.linux.prompts(), ["ask first", "two", "three"]);
    assert_eq!(rig.linux.wants(), ["new", "new"]);
    let is_notice = |line: &&String| line.starts_with("notice");
    assert_eq!(words.iter().filter(is_notice).count(), 0, "{words:#?}");
}

/// Also where that ends what the one before left running.
#[tokio::test(start_paused = true)]
async fn a_new_message_goes_to_a_program_of_whoever_is_signed_in_now() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "behind it").await;
    talk.has("agy: The server runs.").await;
    sleep(Duration::from_secs(30)).await;
    rig.accounts.sign_in_anew(rig.account);
    sleep(Duration::from_secs(30)).await;
    assert_eq!(rig.linux.wants(), ["new"]);
    talk.say("k2", "hello").await;
    talk.has("agy: You said: hello").await;
    assert_eq!(rig.linux.prompts(), ["behind it", "hello"]);
    assert_eq!(rig.linux.wants(), ["new", "new"]);
    assert_eq!(rig.linux.behind(), 0);
}

/// Nor does whoever was signed in before pay for one that comes while a turn of theirs runs.
#[tokio::test(start_paused = true)]
async fn a_turn_of_before_a_sign_in_takes_no_message_more() {
    for is_another in [false, true] {
        let rig = Rig::new();
        let talk = rig.start(new());
        talk.say("k1", "work on it").await;
        comes_to(|| rig.linux.prompts().len() == 1).await;
        sleep(Duration::from_secs(1)).await;
        if is_another {
            rig.accounts.sign_in_anew(rig.account);
        }
        let into_the_turn = ChatAction::Send {
            text: "hello".to_owned(),
            images: Vec::new(),
            when: SendWhen::NextStep,
        };
        talk.act("k2", into_the_turn, Vec::new()).await.unwrap();
        sleep(Duration::from_secs(60)).await;
        assert_eq!(rig.linux.prompts().len(), 1 + usize::from(!is_another));
        if is_another {
            assert_eq!(rig.linux.ended().len(), 0, "their turn goes on");
            talk.stop("k3").await;
        }
        talk.has("agy: You said: hello").await;
        assert_eq!(rig.linux.prompts(), ["work on it", "hello"]);
        assert_eq!(rig.linux.wants().len(), 1 + usize::from(is_another));
    }
}

/// They signed in before there was a way again to the program it had been given to.
#[tokio::test(start_paused = true)]
async fn what_was_said_while_no_way_was_there_is_for_whoever_is_signed_in_by_then() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let no_answer = ApiError::new(ErrorCode::GuestUnreachable, "no answer");
    rig.opener.refuse_next(no_answer);
    rig.linux.break_ways();
    talk.say("k2", "again").await;
    rig.accounts.sign_in_anew(rig.account);
    talk.after(2).await;
    assert_eq!(rig.linux.prompts(), ["hello", "again"]);
    assert_eq!(rig.linux.wants(), ["new", "join", "new"]);
}

#[tokio::test(start_paused = true)]
async fn what_runs_in_the_background_outlives_a_sign_in() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "behind it").await;
    talk.has("agy: The server runs.").await;
    sleep(Duration::from_secs(30)).await;
    rig.accounts.sign_in_anew(rig.account);
    sleep(Duration::from_secs(60)).await;
    assert_eq!((rig.linux.behind(), rig.linux.ended().len()), (1, 0));
}

/// The key is not taken any more, and two more messages wait behind the one that heard of it.
async fn with_a_refused_key(rig: &Rig) -> Talk {
    let talk = rig.start(new());
    // With a picture each goes alone.
    for (key, text) in [("k1", "refuse it"), ("k2", "two"), ("k3", "three")] {
        talk.say_with(key, text, vec![png(key)]).await;
    }
    talk.after(1).await;
    sleep(Duration::from_secs(30)).await;
    assert_eq!(
        rig.linux.prompts(),
        ["refuse it"],
        "the rest waits for the person"
    );
    talk
}

#[tokio::test(start_paused = true)]
async fn what_waits_behind_a_refused_key_goes_to_a_program_with_the_new_one() {
    let rig = Rig::new();
    let talk = with_a_refused_key(&rig).await;
    rig.accounts.sign_in_anew(rig.account);
    comes_to(|| rig.linux.ended().len() == 1).await;
    talk.act("k4", ChatAction::Retry, Vec::new()).await.unwrap();
    talk.has("agy: You said: three").await;
    assert_eq!(rig.linux.prompts(), ["refuse it", "two", "three"]);
    assert_eq!(rig.linux.wants(), ["new", "new"], "with the new key");
}

/// Refused before they said the last of it: with that the person tries again, and what waited goes
/// along.
#[tokio::test(start_paused = true)]
async fn what_waits_behind_a_refused_key_goes_along_with_what_is_said_after_it() {
    let rig = Rig::new();
    let talk = rig.start(new());
    for (key, text) in [("k1", "refuse it"), ("k2", "two")] {
        talk.say_with(key, text, vec![png(key)]).await;
    }
    talk.after(1).await;
    assert_eq!(rig.linux.prompts(), ["refuse it"]);
    talk.say_with("k3", "three", vec![png("k3")]).await;
    talk.after(3).await;
    assert_eq!(rig.linux.prompts(), ["refuse it", "two", "three"]);
}

#[tokio::test(start_paused = true)]
async fn one_whose_messages_wait_for_the_person_makes_room() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = with_a_refused_key(&rig).await;
    let other = rig.talked().await;
    assert!(talk.now().ended.is_none() && other.now().ended.is_none());
    assert_eq!(rig.linux.running(), 1);
}
