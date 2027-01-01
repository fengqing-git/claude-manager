//! Messages, the turns they begin, and the person's say in them.

mod agy_support;

use agy_support::{Lab, Talk, UNSURE, config, image};
use cm_chat::agy::{AgyFact, AgyNews, AgyStart};
use cm_chat::conversation::{CommandRefused, PersonMessages};
use cm_chat_proto::{ChatCommandResult, ConversationState, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::json;

fn at_work(talk: &mut Talk, id: &str) {
    let args = json!({ "CommandLine": "sleep 9" });
    talk.call(id, "run_command", &args, "in_progress");
}

#[test]
fn messages_wait_for_the_turn_and_go_together() {
    let mut talk = Talk::started();
    talk.send("One.").expect("taken");
    assert_eq!(
        talk.send("Two.").expect("taken"),
        ChatCommandResult::Queued { position: 1 }
    );
    talk.send("Three.").expect("taken");
    assert_eq!(talk.prompts(), ["One."]);
    talk.replies(1, "First.");
    assert_eq!(talk.prompts(), ["One.", "Two.\n\nThree."]);
    talk.replies(3, "Rest.");
    assert_eq!(
        talk.picture(),
        [
            "> One.",
            "said First.",
            "end done 10",
            "> Two.\n\nThree.",
            "said Rest.",
            "end done 10",
            "-- idle",
        ]
    );
}

#[test]
fn one_that_waits_can_be_taken_back_and_changed() {
    let mut talk = Talk::started();
    talk.send("One.").expect("taken");
    talk.send("Two, wrong.").expect("taken");
    talk.send("Three.").expect("taken");
    let entry = talk.viewer.queue[0].id.clone();
    let unqueue = json!({ "kind": "unqueue", "entry": entry, "isBackToBox": true });
    let back = talk.command(unqueue.clone()).expect("taken back");
    let ChatCommandResult::Withdrawn { text, .. } = back else {
        panic!("{back:?}");
    };
    assert_eq!(text, "Two, wrong.");
    assert!(matches!(
        talk.command(unqueue),
        Err(CommandRefused::NoEntry)
    ));
    talk.replies(1, "First.");
    assert_eq!(talk.prompts(), ["One.", "Three."]);
}

#[test]
fn a_command_sent_twice_is_carried_out_once() {
    let mut talk = Talk::started();
    for _ in 0..2 {
        talk.send_as("same-key", "One.", Vec::new()).expect("taken");
    }
    talk.replies(1, "First.");
    assert_eq!(talk.prompts(), ["One."]);
    assert_eq!(talk.state(), ConversationState::Idle);
}

/// `agy` hears nothing of why, and its turn ends there.
#[test]
fn the_reason_for_a_no_goes_as_the_next_message_once_the_turn_is_over() {
    let mut talk = Talk::started();
    talk.send("Clean up.").expect("taken");
    talk.send("And then rest.").expect("taken");
    talk.asks("1", "call-1", "rm -r old");
    talk.answers("deny", Some("Not that folder: take the new one."));
    assert_eq!(talk.answered("1").unwrap()["outcome"]["optionId"], "deny");
    assert_eq!(talk.prompts(), ["Clean up."], "the turn still runs");
    talk.call(
        "call-1",
        "run_command",
        &json!({ "CommandLine": "rm -r old" }),
        "failed",
    );
    talk.counts();
    assert_eq!(talk.prompts(), ["Clean up."]);
    talk.ends(true);
    let why = "Not that folder: take the new one.";
    assert_eq!(talk.prompts()[1], format!("{why}\n\nAnd then rest."));
    talk.replies(4, "The new one, then.");
    assert_eq!(talk.prompts().len(), 2, "once");
    assert_eq!(
        talk.picture(),
        [
            "> Clean up.",
            "Bash rm -r old: stopped refused",
            "card deny",
            "end stopped 10",
            &format!("> {why}\n\nAnd then rest."),
            "said The new one, then.",
            "end done 10",
            "-- idle",
        ]
    );
}

#[test]
fn a_no_without_a_reason_leaves_it_there() {
    let mut talk = Talk::started();
    talk.send("Clean up.").expect("taken");
    talk.asks("1", "call-1", "rm -r old");
    talk.answers("deny", None);
    talk.counts();
    talk.ends(true);
    assert_eq!(talk.prompts(), ["Clean up."]);
    assert_eq!(
        talk.picture(),
        [
            "> Clean up.",
            "Bash rm -r old: stopped refused",
            "card deny",
            "notice turn_stopped_by_denial",
            "end stopped 10",
            "-- idle",
        ]
    );
}

/// Stopped, or with its program gone: the reason is neither lost nor said twice.
#[test]
fn the_reason_for_a_no_is_not_lost_when_the_turn_ends_otherwise() {
    let mut talk = Talk::started();
    talk.send("Clean up.").expect("taken");
    talk.asks("1", "call-1", "rm -r old");
    talk.answers("deny", Some("Not that one."));
    talk.stop().expect("a stop");
    let prompt = talk.last("session/prompt").unwrap();
    talk.answer(&prompt["id"], json!({ "stopReason": "cancelled" }));
    assert_eq!(talk.prompts(), ["Clean up.", "Not that one."]);

    let mut talk = Talk::started();
    talk.send("Clean up.").expect("taken");
    talk.asks("1", "call-1", "rm -r old");
    talk.answers("deny", Some("Not that one."));
    talk.fact(AgyFact::RelayExited);
    let mut talk = talk.taken_up();
    talk.fact(AgyFact::RelayOpened);
    talk.take_sent();
    talk.answer(
        &talk.last("initialize").unwrap()["id"],
        json!({ "protocolVersion": 1 }),
    );
    talk.update(json!({
        "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "Clean up." },
    }));
    talk.answer_settings();
    assert_eq!(talk.prompts(), ["Not that one."]);
}

#[test]
fn what_is_allowed_for_the_conversation_is_not_asked_again() {
    let mut talk = Talk::started();
    talk.send("Try it.").expect("taken");
    talk.asks("1", "call-1", "just test");
    talk.answers("allowSession", None);
    talk.ran("call-1", "just test", "ok");
    talk.asks("2", "call-2", "just test");
    assert_eq!(talk.answered("2").unwrap()["outcome"]["optionId"], "allow");
    assert_eq!(talk.waiting_cards(), [""; 0]);
    // Another command is another matter.
    talk.asks("3", "call-3", "just test --all");
    assert_eq!(talk.answered("3"), None);
    assert_eq!(talk.waiting_cards().len(), 1);
}

#[test]
fn a_command_that_leaves_the_sandbox_is_asked_about_though_the_same_was_allowed() {
    let mut talk = Talk::started();
    talk.send("Try it.").expect("taken");
    let outside = json!({ "CommandLine": "just test", "BypassSandbox": true });
    let lasting = json!({ "kind": "permission", "decision": "allowSession" });
    talk.asks_for("1", "call-1", "run_command", &outside);
    talk.asks("2", "call-2", "just test");
    let inside = talk.waiting_cards().pop().expect("two cards");
    talk.answer_card(&inside, lasting.clone())
        .expect("an answer");
    assert_eq!(talk.answered("2").unwrap()["outcome"]["optionId"], "allow");
    assert_eq!(talk.answered("1"), None, "it waited beside the other");
    talk.asks_for("3", "call-3", "run_command", &outside);
    assert_eq!(talk.answered("3"), None);
    let waiting = talk.waiting_cards();
    assert_eq!(waiting.len(), 2);
    for card in waiting {
        assert!(matches!(
            talk.answer_card(&card, lasting.clone()),
            Err(CommandRefused::AnswerMismatch)
        ));
    }
    // Inside it still goes by itself.
    talk.asks("4", "call-4", "just test");
    assert_eq!(talk.answered("4").unwrap()["outcome"]["optionId"], "allow");
}

/// The person has a server that reads like one of this app's own.
#[test]
fn what_is_allowed_is_the_one_servers_tool() {
    let mut talk = Talk::started();
    talk.send("Try it.").expect("taken");
    let of = |server: &str| json!({ "ServerName": server, "ToolName": "run", "Arguments": {} });
    talk.asks_for("1", "call-1", "call_mcp_tool", &of("host"));
    talk.answers("allowSession", None);
    talk.asks_for("2", "call-2", "call_mcp_tool", &of("host"));
    assert_eq!(talk.answered("2").unwrap()["outcome"]["optionId"], "allow");
    talk.asks_for("3", "call-3", "call_mcp_tool", &of("claude-manager_host"));
    assert_eq!(talk.answered("3"), None);
    assert_eq!(talk.waiting_cards().len(), 1);
}

#[test]
fn with_everything_allowed_the_app_says_yes_by_itself() {
    let mut talk = Talk::started();
    talk.set_mode("bypass").expect("taken");
    talk.answer_settings();
    talk.send("Go.").expect("taken");
    talk.answer_settings();
    talk.asks("1", "call-1", "make");
    assert_eq!(talk.answered("1").unwrap()["outcome"]["optionId"], "allow");
    talk.ran("call-1", "make", "made");
    talk.replies(3, "Made.");
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "Bash make: done made",
            "said Made.",
            "end done 10",
            "-- idle"
        ]
    );
}

#[test]
fn a_stop_ends_what_runs_and_answers_every_card() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.says(1, "I will ");
    talk.asks("1", "call-1", "make");
    talk.stop().expect("a stop");
    assert_eq!(
        talk.answered("1").unwrap()["outcome"]["outcome"],
        "cancelled"
    );
    assert!(talk.last("session/cancel").is_some());
    let prompt = talk.last("session/prompt").unwrap();
    talk.answer(&prompt["id"], json!({ "stopReason": "cancelled" }));
    // Words behind the end belong to it, and begin no turn.
    talk.says(1, "make it.");
    assert_eq!(talk.state(), ConversationState::Idle);
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "said I will make it.",
            "Bash make: stopped",
            "card cancelled",
            "notice turn_stopped",
            "end stopped 0",
            "-- idle",
        ]
    );
}

/// Nobody hears the stop: the conversation is taken up by another program.
#[test]
fn a_stop_nobody_answers_ends_the_program() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.stop().expect("a stop");
    talk.advance(19_000);
    assert!(!talk.engine.is_ended());
    let stops = talk
        .sent
        .iter()
        .filter(|line| line["method"] == "session/cancel");
    assert_eq!(stops.count(), 2);
    talk.advance(2_000);
    assert!(talk.engine.is_ended() && talk.is_closed);
}

/// The first message's request fails, and one that went in behind it is never answered.
#[test]
fn a_message_behind_a_failed_one_is_sent_again() {
    let mut talk = Talk::started();
    talk.send("FIRST").expect("taken");
    at_work(&mut talk, "call-1");
    talk.next_step("two", "SECOND", Vec::new()).expect("taken");
    let [first, second] = [0, 1].map(|at| {
        let prompts = talk
            .sent
            .iter()
            .filter(|line| line["method"] == "session/prompt");
        prompts.collect::<Vec<_>>()[at].clone()
    });
    talk.answer(&first["id"], json!({ "stopReason": "end_turn" }));
    talk.ran("call-1", "sleep 9", "slept");
    let error = "Error 400, Message: bad request of the bed, Status: INVALID_ARGUMENT, Details: []";
    talk.says(
        2,
        &format!("\n⚠ agent executor error: generating and executing: {error}\n"),
    );
    assert_eq!(talk.last("session/cancel"), None);
    talk.advance(1_600);
    assert!(
        talk.last("session/cancel").is_some(),
        "nothing else ends it"
    );
    talk.answer(&second["id"], json!({ "stopReason": "cancelled" }));
    assert_eq!(talk.prompts(), ["FIRST", "SECOND", "SECOND"]);
    talk.replies(5, "answered");
    assert_eq!(
        talk.picture(),
        [
            "> FIRST",
            "Bash sleep 9: done slept",
            &format!("notice turn_error detail=generating and executing: {error}"),
            "end error 0",
            "> SECOND",
            "said answered",
            "end done 10",
            "-- idle",
        ]
    );
}

/// Each goes in while a tool works: the first is read before the second.
#[test]
fn two_messages_for_the_next_step_both_stand_there() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    at_work(&mut talk, "call-1");
    talk.next_step("two", "Quick!", Vec::new()).expect("taken");
    talk.next_step("three", "And quiet.", Vec::new())
        .expect("taken");
    talk.answers_prompt(0);
    // Were both unread, nobody would know where the first one stands.
    assert_eq!(talk.prompts(), ["Go.", "Quick!"]);
    talk.ran("call-1", "sleep 9", "slept");
    at_work(&mut talk, "call-2");
    talk.answers_prompt(1);
    talk.ran("call-2", "sleep 9", "slept");
    talk.replies(5, "Quick and quiet.");
    assert_eq!(talk.prompts(), ["Go.", "Quick!", "And quiet."]);
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "Bash sleep 9: done slept",
            "> Quick!",
            "Bash sleep 9: done slept",
            "> And quiet.",
            "said Quick and quiet.",
            "end done 10",
            "-- idle",
        ]
    );
}

/// The turn failed just before a message went into it: `agy` begins another with that.
#[test]
fn a_message_that_comes_with_an_error_begins_a_turn_of_its_own() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    at_work(&mut talk, "call-1");
    talk.next_step("two", "Quick!", Vec::new()).expect("taken");
    talk.ran("call-1", "sleep 9", "slept");
    talk.says(
        2,
        "\n⚠ agent executor error: generating and executing: the moon\n",
    );
    talk.answers_prompt(0);
    talk.replies(5, "Quick, then.");
    assert_eq!(talk.prompts(), ["Go.", "Quick!"]);
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "Bash sleep 9: done slept",
            "notice turn_error detail=generating and executing: the moon",
            "end error 0",
            "> Quick!",
            "said Quick, then.",
            "end done 10",
            "-- idle",
        ]
    );
}

#[test]
fn a_message_that_was_to_be_stopped_with_the_failed_turn_has_one_of_its_own() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    at_work(&mut talk, "call-1");
    talk.next_step("two", "Quick!", Vec::new()).expect("taken");
    talk.ran("call-1", "sleep 9", "slept");
    talk.says(
        2,
        "\n⚠ agent executor error: generating and executing: the moon\n",
    );
    talk.answers_prompt(0);
    // Nothing is heard, as if it were never answered; and then it is after all.
    talk.advance(2_000);
    assert!(talk.last("session/cancel").is_some());
    talk.says(5, "Quick, th");
    let second = talk.last("session/prompt").expect("the second");
    talk.answer(&second["id"], json!({ "stopReason": "cancelled" }));
    assert_eq!(talk.prompts(), ["Go.", "Quick!"]);
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "Bash sleep 9: done slept",
            "notice turn_error detail=generating and executing: the moon",
            "end error 0",
            "> Quick!",
            "said Quick, th",
            "notice turn_stopped",
            "end stopped 0",
            "-- idle",
        ]
    );
}

/// The conversation's own turn goes on, and the reason is for the conversation's own model.
#[test]
fn the_reason_for_a_no_to_a_subagent_goes_as_the_next_message() {
    let mut talk = Talk::started();
    talk.send("Send one off.").expect("taken");
    talk.asks(
        "1",
        "00000000-0000-4000-8000-0000000000aa:call-1",
        "rm -r old",
    );
    talk.answers("deny", Some("Not that folder."));
    assert_eq!(talk.answered("1").unwrap()["outcome"]["optionId"], "deny");
    assert_eq!(talk.prompts(), ["Send one off."]);
    talk.replies(3, "It could not.");
    assert_eq!(talk.prompts(), ["Send one off.", "Not that folder."]);
    let picture = talk.picture();
    assert!(picture.contains(&"end done 10".to_owned()), "{picture:?}");
}

#[test]
fn two_reasons_go_in_the_order_they_were_given() {
    let mut talk = Talk::started();
    talk.send("Send them off.").expect("taken");
    talk.send("And then this.").expect("taken");
    for (request, why) in [("1", "First reason."), ("2", "Second reason.")] {
        let id = format!("00000000-0000-4000-8000-0000000000aa:call-{request}");
        talk.asks(request, &id, "rm -r old");
        talk.answers("deny", Some(why));
    }
    talk.replies(3, "They could not.");
    let expected = "First reason.\n\nSecond reason.\n\nAnd then this.";
    assert_eq!(talk.prompts()[1..], [expected]);
}

/// Told again behind the end, a call that is over is not drawn once more.
#[test]
fn late_news_of_a_call_is_no_other_call() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.ran("call-1", "make", "made");
    talk.replies(3, "Made.");
    let before = talk.picture();
    talk.ran("call-1", "make", "made");
    assert_eq!(talk.picture(), before);
}

#[test]
fn a_message_for_the_next_step_goes_while_a_tool_works() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.says(1, "I will.");
    talk.next_step("two", "Quick!", Vec::new()).expect("taken");
    assert_eq!(talk.prompts(), ["Go."], "the model talks");
    at_work(&mut talk, "call-1");
    assert_eq!(talk.prompts(), ["Go.", "Quick!"]);
    let first = talk
        .sent
        .iter()
        .find(|line| line["method"] == "session/prompt");
    let first = first.unwrap()["id"].clone();
    talk.answer(
        &first,
        json!({ "stopReason": "end_turn", "usage": agy_support::usage() }),
    );
    assert_eq!(
        talk.state(),
        ConversationState::Replying,
        "it goes on under the next one"
    );
    talk.ran("call-1", "sleep 9", "slept");
    talk.replies(3, "Quick, then.");
    assert_eq!(
        talk.picture(),
        [
            "> Go.",
            "said I will.",
            "Bash sleep 9: done slept",
            "> Quick!",
            "said Quick, then.",
            "end done 20",
            "-- idle",
        ]
    );
}

/// The program works as whoever was signed in before: the turn that runs is theirs, no other is.
#[test]
fn once_somebody_else_is_signed_in_a_message_waits_for_the_turns_end() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    at_work(&mut talk, "call-1");
    talk.fact(AgyFact::AnotherSignIn);
    talk.next_step("two", "Quick!", Vec::new()).expect("taken");
    talk.ran("call-1", "sleep 9", "slept");
    at_work(&mut talk, "call-2");
    assert_eq!(talk.prompts(), ["Go."]);
    talk.ran("call-2", "sleep 9", "slept");
    talk.replies(3, "Done.");
    assert_eq!(talk.prompts(), ["Go.", "Quick!"]);
}

#[test]
fn where_the_person_is_answered_at_once_a_long_silence_is_cut_short() {
    let mut config = config(AgyStart::New);
    config.person = PersonMessages::AtOnce;
    let mut talk = Talk::started_with(config);
    talk.send("Go.").expect("taken");
    talk.says(1, "Once upon a time");
    talk.send("Stop that.").expect("taken");
    talk.advance(11_000);
    assert_eq!(talk.last("session/cancel"), None);
    talk.advance(2_000);
    assert!(talk.last("session/cancel").is_some());
    let prompt = talk.last("session/prompt").unwrap();
    talk.answer(&prompt["id"], json!({ "stopReason": "cancelled" }));
    assert_eq!(talk.prompts(), ["Go.", "Stop that."]);
    let picture = talk.picture();
    assert!(
        picture.contains(&"notice turn_stopped_for_person".to_owned()),
        "{picture:?}"
    );
}

/// In the conversation of someone who is answered at once, a message of the app's own waits
/// behind a turn, which `ends`.
fn with_news(ends: impl FnOnce(Lab) -> Lab) -> Lab {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.send("Go.");
    lab.agy.says(&mut lab.talk, "Once upon a time");
    let news = lab.talk.next_step("news", "News.", Vec::new());
    news.expect("taken");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go."], "it waits for the turn");
    ends(lab)
}

#[test]
fn the_apps_own_messages_wait_behind_a_stop_until_the_model_goes_on() {
    let mut lab = with_news(|mut lab| {
        lab.talk.stop().expect("a stop");
        lab.agy.serve(&mut lab.talk);
        lab
    });
    lab.talk.advance(600_000);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go."], "nothing goes on by itself");
    lab.send("On.");
    lab.reply("I go on.");
    lab.reply("I see.");
    assert_eq!(lab.agy.asked(), ["Go.", "On.", "News."]);
    // The person's message was there already as the turn was stopped for it.
    let mut lab = with_news(|mut lab| {
        lab.talk.send("Quick.").expect("taken");
        lab.talk.advance(13_000);
        lab.agy.serve(&mut lab.talk);
        lab
    });
    assert_eq!(lab.agy.asked(), ["Go.", "Quick."]);
    lab.reply("Quick, then.");
    assert_eq!(lab.agy.asked(), ["Go.", "Quick.", "News."]);
    assert_eq!(lab.talk.viewer.queue, []);
}

/// The stop is the person's last word also where the model did not say one yet, and where it just
/// said its last: what the app itself says begins no turn behind it.
#[test]
fn a_stop_keeps_the_apps_own_messages_whatever_the_model_said_by_then() {
    for (has_said, is_over) in [(false, false), (true, true)] {
        let mut lab = Lab::of(PersonMessages::AtOnce);
        lab.send("Go.");
        if has_said {
            lab.says("Once upon a time");
        }
        let news = lab.talk.next_step("news", "News.", Vec::new());
        news.expect("taken");
        lab.talk.stop().expect("a stop");
        if is_over {
            lab.agy.ends(&mut lab.talk);
        }
        lab.agy.serve(&mut lab.talk);
        lab.talk.advance(600_000);
        lab.agy.serve(&mut lab.talk);
        let case = format!("{has_said} {is_over}");
        assert_eq!(lab.agy.asked(), ["Go."], "{case}");
        assert_eq!(lab.talk.state(), ConversationState::Idle, "{case}");
        lab.send("On.");
        lab.reply("I go on.");
        lab.reply("I see.");
        assert_eq!(lab.agy.asked(), ["Go.", "On.", "News."], "{case}");
        assert_eq!(lab.talk.viewer.queue, [], "{case}");
    }
}

/// Their message did not reach `agy`, and they stop it before there is another program: it goes no
/// more, and what the app itself says waits for the person as behind any other stop.
#[test]
fn a_stop_while_no_program_is_there_keeps_the_apps_own_messages_too() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.turn("Go.", "Done.");
    lab.talk.send("More.").expect("taken");
    lab.is_given_nothing();
    let news = lab.talk.next_step("news", "News.", Vec::new());
    news.expect("taken");
    lab.talk.stop().expect("a stop");
    let mut lab = lab.with(|talk| talk);
    lab.talk.advance(600_000);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go."]);
    lab.send("On.");
    for _ in 0..3 {
        if lab.agy.is_running() {
            lab.reply("I see.");
        }
    }
    let asked = lab.agy.asked().join("\n\n");
    assert!(asked.contains("On."), "{asked}");
    assert!(asked.ends_with("News."), "{asked}");
}

/// The program is gone, and the one before it had their message all the same: the stop meanwhile
/// is their last word on what the app itself says.
#[test]
fn a_stop_holds_though_the_program_before_had_the_message() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.turn("Go.", "Done.");
    lab.send("More.");
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayLost);
    let news = lab.talk.next_step("news", "News.", Vec::new());
    news.expect("taken");
    lab.talk.stop().expect("a stop");
    let mut lab = lab.with(|talk| talk);
    lab.talk.advance(600_000);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go.", "More."]);
    lab.send("On.");
    lab.reply("I go on.");
    lab.reply("I see.");
    assert_eq!(lab.agy.asked(), ["Go.", "More.", "On.", "News."]);
}

/// Behind a stop the person sends again what was refused, which is their next word: that is
/// refused once more, and what the app itself says goes all the same.
#[test]
fn what_is_sent_again_in_vain_is_a_word_behind_a_stop() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.turn("Go.", "Done.");
    lab.agy.refuses_pictures = true;
    let picture = vec![image("red")];
    lab.talk.send_as("red", "Red.", picture).expect("taken");
    lab.agy.serve(&mut lab.talk);
    for (key, words) in [("work", "Work."), ("news", "News.")] {
        let taken = lab.talk.next_step(key, words, Vec::new());
        taken.expect("taken");
        lab.agy.serve(&mut lab.talk);
        if key == "work" {
            lab.says("I begin.");
        }
    }
    assert_eq!(lab.agy.asked(), ["Go.", "Work."]);
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(600_000);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go.", "Work."]);
    lab.talk.command(json!({ "kind": "retry" })).expect("sent");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go.", "Work.", "News."]);
}

/// Everything `agy` was asked, one behind the other.
fn all_asked(lab: &Lab) -> Vec<String> {
    let asked = lab.agy.asked().join("\n\n");
    asked.split("\n\n").map(str::to_owned).collect()
}

/// One of the person's was refused and waits for them, and the app works.
fn with_red_waiting() -> Lab {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.turn("Go.", "Done.");
    lab.agy.refuses_pictures = true;
    let picture = vec![image("red")];
    lab.talk.send_as("red", "Red.", picture).expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.refuses_pictures = false;
    let work = lab.talk.next_step("work", "Work.", Vec::new());
    work.expect("taken");
    lab
}

/// What waits for the person to be sent again is no word of theirs behind a stop.
#[test]
fn a_stop_while_no_program_is_there_holds_with_one_that_waits_for_them() {
    let mut lab = with_red_waiting();
    lab.is_given_nothing();
    let news = lab.talk.next_step("news", "News.", Vec::new());
    news.expect("taken");
    lab.talk.stop().expect("a stop");
    let mut lab = lab.with(|talk| talk);
    lab.talk.advance(600_000);
    lab.agy.serve(&mut lab.talk);
    assert!(!all_asked(&lab).contains(&"News.".to_owned()));
    lab.talk.command(json!({ "kind": "retry" })).expect("sent");
    lab.agy.serve(&mut lab.talk);
    for _ in 0..4 {
        if lab.agy.is_running() {
            lab.reply("I see.");
        }
    }
    let asked = all_asked(&lab);
    assert!(asked.contains(&"Red.".to_owned()), "{asked:?}");
    assert!(asked.contains(&"News.".to_owned()), "{asked:?}");
}

/// Behind a stop the person has something sent again, or told now, and the model fails before it
/// says a word: what the app itself says had their word, and goes.
#[test]
fn what_the_person_has_sent_again_is_a_word_whatever_comes_of_it() {
    let retry = |lab: &mut Lab| lab.talk.command(json!({ "kind": "retry" }));
    let tell_now = |lab: &mut Lab| lab.talk.desktop(json!({ "kind": "tellNow" }));
    for (case, word) in [
        ("retry", &retry as &dyn Fn(&mut Lab) -> _),
        ("tell now", &tell_now),
    ] {
        let mut lab = with_red_waiting();
        lab.agy.serve(&mut lab.talk);
        lab.says("I begin.");
        let news = lab.talk.next_step("news", "News.", Vec::new());
        news.expect("taken");
        lab.talk.stop().expect("a stop");
        lab.agy.serve(&mut lab.talk);
        lab.talk.advance(600_000);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(all_asked(&lab), ["Go.", "Work."], "{case}");
        word(&mut lab).expect("done");
        lab.agy.serve(&mut lab.talk);
        assert_eq!(all_asked(&lab), ["Go.", "Work.", "Red."], "{case}");
        lab.agy
            .fails(&mut lab.talk, "the moon is in the way", false);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(all_asked(&lab), ["Go.", "Work.", "Red.", "News."], "{case}");
    }
}

/// The person says how it goes on from a plan, and with nothing of theirs to go that is no word on
/// it.
#[test]
fn what_is_told_now_goes_past_no_plan() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.talk.set_mode("plan").expect("a choice");
    lab.agy.serve(&mut lab.talk);
    lab.send("Build it.");
    lab.agy.plans(&mut lab.talk, "# Do it");
    lab.reply("Look.");
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
    let news = lab.talk.next_step("news", "News.", Vec::new());
    news.expect("taken");
    let now = lab.talk.desktop(json!({ "kind": "tellNow" }));
    now.expect("told");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(all_asked(&lab), ["Build it."]);
    assert_eq!(lab.talk.asked_plan().as_deref(), Some("# Do it"));
}

/// A command is turned down just as the person wants told now what waits behind it. Sent again it
/// goes into no turn that runs, but begins its own.
#[test]
fn a_command_that_comes_back_begins_a_turn_of_its_own() {
    for person in [
        PersonMessages::AtOnce,
        PersonMessages::NextStep,
        PersonMessages::AfterTurn,
    ] {
        let mut lab = Lab::of(person);
        lab.talk.set_mode("plan").expect("a choice");
        lab.agy.serve(&mut lab.talk);
        lab.turn("Go.", "Done.");
        lab.agy.unguarded = Some(UNSURE);
        lab.talk.is_guarded = None;
        for words in ["/goal One.", "Two."] {
            lab.talk.send(words).expect("taken");
        }
        let now = lab.talk.desktop(json!({ "kind": "tellNow" }));
        now.expect("told");
        lab.agy.serve(&mut lab.talk);
        lab.agy.unguarded = None;
        lab.talk.is_guarded = Some(true);
        let news = lab.talk.next_step("news", "News.", Vec::new());
        news.expect("taken");
        lab.agy.serve(&mut lab.talk);
        lab.agy.calls(&mut lab.talk, "make", false);
        lab.talk.command(json!({ "kind": "retry" })).expect("sent");
        lab.agy.serve(&mut lab.talk);
        let is_goal = |words: &String| words.contains("One.");
        assert!(!all_asked(&lab).iter().any(is_goal), "{person:?}");
        lab.agy.is_done(&mut lab.talk, "fine");
        for _ in 0..4 {
            if lab.agy.is_running() {
                lab.reply("I see.");
            }
        }
        assert!(all_asked(&lab).iter().any(is_goal), "{person:?}");
    }
}

/// What the app says while an earlier word of its own is held back for the person's messages goes
/// behind that one.
#[test]
fn what_the_app_says_since_stands_behind_what_is_held() {
    let mut lab = with_news(|mut lab| {
        for (key, words) in [("one", "Quick."), ("two", "And this.")] {
            let picture = vec![image(key)];
            lab.talk.send_as(key, words, picture).expect("taken");
        }
        lab.talk.advance(13_000);
        lab.agy.serve(&mut lab.talk);
        lab
    });
    assert_eq!(lab.agy.asked(), ["Go.", "Quick."]);
    let more = lab.talk.next_step("more", "More.", Vec::new());
    more.expect("taken");
    lab.agy
        .fails(&mut lab.talk, "the moon is in the way", false);
    lab.agy.serve(&mut lab.talk);
    for _ in 0..3 {
        lab.reply("I see.");
    }
    let asked = lab.agy.asked().join("\n\n");
    let asked: Vec<&str> = asked.split("\n\n").collect();
    assert_eq!(asked, ["Go.", "Quick.", "And this.", "News.", "More."]);
}

/// A picture is refused just as the person wants told now what waits behind it. Sent again, that
/// message goes first as well.
#[test]
fn what_comes_back_goes_before_what_was_to_be_told_now() {
    let mut lab = Lab::of(PersonMessages::AfterTurn);
    lab.agy.refuses_pictures = true;
    let picture = vec![image("one")];
    lab.talk.send_as("one", "One.", picture).expect("taken");
    lab.talk.send("Two.").expect("taken");
    let now = lab.talk.desktop(json!({ "kind": "tellNow" }));
    now.expect("told");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), [""; 0]);
    lab.agy.refuses_pictures = false;
    lab.talk.command(json!({ "kind": "retry" })).expect("sent");
    lab.agy.serve(&mut lab.talk);
    lab.reply("I see.");
    lab.reply("I see.");
    let asked = lab.agy.asked().join("\n\n");
    let asked: Vec<&str> = asked.split("\n\n").collect();
    assert_eq!(asked, ["One.", "Two."]);
}

/// The turn was stopped for a message of the person's. As soon as the model is at that, what the
/// app itself says goes along: not only once it is over.
#[test]
fn the_apps_own_messages_go_into_the_turn_the_model_goes_on_with() {
    let mut lab = with_news(|mut lab| {
        lab.talk.send("Quick.").expect("taken");
        lab.talk.advance(13_000);
        lab.agy.serve(&mut lab.talk);
        lab
    });
    assert_eq!(lab.agy.asked(), ["Go.", "Quick."]);
    lab.agy.calls(&mut lab.talk, "make", false);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go.", "Quick.", "News."]);
}

#[test]
fn where_nobody_stopped_the_turn_the_apps_own_messages_go() {
    let lab = with_news(|mut lab| {
        lab.agy.calls(&mut lab.talk, "rm -r old", true);
        lab.talk.answers("deny", None);
        lab.agy.serve(&mut lab.talk);
        lab
    });
    assert_eq!(lab.agy.asked(), ["Go.", "News."], "after a no");
    let lab = with_news(Lab::reopened);
    assert_eq!(lab.agy.asked(), ["Go.", "News."], "the program was gone");
}

/// Only the first of what waits for the person is marked. The rest stands behind it.
#[test]
fn what_waits_for_the_person_needs_no_program() {
    let mut talk = Talk::started();
    assert!(!talk.engine.has_next());
    for words in ["Go.", "Then this.", "And that."] {
        talk.send(words).expect("taken");
    }
    assert!(talk.engine.has_next());
    talk.fails(
        1,
        "Error 400, Message: API key not valid., Status: INVALID_ARGUMENT, Details: []",
    );
    assert!(!talk.engine.has_next());
    talk.fact(AgyFact::RelayLost);
    assert!(!talk.engine.has_next());
    talk.command(json!({ "kind": "retry" })).expect("taken");
    assert!(talk.engine.has_next());
    // The app's own, behind a stop.
    let lab = with_news(|mut lab| {
        assert!(lab.talk.engine.has_next());
        lab.talk.stop().expect("a stop");
        lab.agy.serve(&mut lab.talk);
        lab
    });
    assert!(!lab.talk.engine.has_next());
}

/// What a program was given and nobody heard an answer to goes to the next one, or is looked for
/// there.
#[test]
fn what_nobody_answered_needs_another_program() {
    for fact in [AgyFact::RelayLost, AgyFact::WrittenBeside] {
        let mut talk = Talk::started();
        talk.send("Go.").expect("taken");
        talk.fact(fact.clone());
        assert!(talk.engine.has_next(), "{fact:?}");
    }
}

#[test]
fn a_choice_made_in_a_turn_holds_from_the_next_message_on() {
    let mut talk = Talk::started();
    talk.send("One.").expect("taken");
    talk.take_sent();
    talk.set_mode("plan").expect("taken");
    talk.set_model("gemini-3-argon").expect("taken");
    talk.set_effort("low").expect("taken");
    assert_eq!(talk.take_sent(), Vec::<serde_json::Value>::new());
    talk.send("Two.").expect("taken");
    talk.replies(1, "First.");
    talk.answer_settings();
    let asked: Vec<String> = talk
        .sent
        .iter()
        .filter(|line| {
            line["method"]
                .as_str()
                .is_some_and(|method| method.starts_with("session/"))
        })
        .skip(3)
        .map(|line| {
            let params = &line["params"];
            let words = [
                &params["modeId"],
                &params["value"],
                &params["prompt"][0]["text"],
            ];
            words.iter().filter_map(|word| word.as_str()).collect()
        })
        .collect();
    assert_eq!(asked, ["plan", "gemini-3-argon", "low", "Two."]);
    let controls = talk.engine.chat_controls();
    assert_eq!(controls.mode, Some(PermissionModeId::Plan));
}

#[test]
fn pictures_go_along_and_a_bad_one_says_so() {
    let mut talk = Talk::started();
    let images = vec![agy_support::image("img-1"), agy_support::image("img-2")];
    talk.send_as("one", "Look.", images).expect("taken");
    assert_eq!(talk.images.len(), 1);
    assert_eq!(talk.images[0].len(), 2);
    let prompt = talk.last("session/prompt").unwrap();
    talk.refuse(
        &prompt["id"],
        -32602,
        "Invalid prompt: prompt[2]: image: invalid image/png payload: invalid or corrupt image/png",
    );
    assert_eq!(
        talk.picture(),
        [
            "notice image_failed image=2 images=2 reason=format",
            "queued Look. failed",
            "-- idle",
        ]
    );
    // Taken back and sent without it, it goes.
    let entry = talk.viewer.queue[0].id.clone();
    talk.command(json!({ "kind": "unqueue", "entry": entry }))
        .expect("taken back");
    talk.send_as("two", "Look.", vec![agy_support::image("img-1")])
        .expect("taken");
    talk.replies(1, "Nice.");
    assert_eq!(talk.state(), ConversationState::Idle);
    assert_eq!(talk.news.last(), Some(&AgyNews::Worked));
}

#[test]
fn an_image_that_cannot_be_read_here_keeps_its_message() {
    let mut talk = Talk::started();
    talk.send_as("one", "Look.", vec![agy_support::image("img-1")])
        .expect("taken");
    talk.fact(AgyFact::ImageFailed {
        image: "img-1".to_owned(),
        reason: "gone".to_owned(),
    });
    assert_eq!(talk.state(), ConversationState::Idle);
    assert_eq!(
        talk.picture(),
        [
            "notice image_failed image=1 images=1 reason=gone",
            "queued Look. failed",
            "-- idle",
        ]
    );
}

#[test]
fn a_question_is_declined_and_the_turn_goes_on() {
    let mut talk = Talk::started();
    talk.send("Ask me.").expect("taken");
    let session = talk.session();
    talk.feed(json!({
        "id": "7", "method": "elicitation/create",
        "params": { "sessionId": session, "mode": "form", "message": "Which?", "requestedSchema": {} },
    }));
    let answer = talk.answered("7").expect("an answer");
    assert!(
        answer["action"] == "cancel" || answer["action"] == "decline",
        "{answer}"
    );
    talk.replies(2, "Never mind.");
    assert_eq!(talk.state(), ConversationState::Idle);
}

/// What the program says once more is known by its number.
#[test]
fn a_line_that_comes_twice_is_read_once() {
    let mut talk = Talk::started();
    talk.send("Go.").expect("taken");
    talk.says(1, "Here");
    talk.line -= 1;
    talk.says(1, "Here");
    talk.replies(1, " it is.");
    assert_eq!(
        talk.picture(),
        ["> Go.", "said Here it is.", "end done 10", "-- idle"]
    );
}
