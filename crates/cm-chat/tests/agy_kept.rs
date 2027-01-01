//! What waits for the person, and what goes meanwhile: nobody may be there for hours, and what the
//! app itself says in a conversation, as a member's report, waits for nobody.

mod agy_support;

use agy_support::{Lab, UNGUARDED, UNSURE, image};
use cm_chat::agy::AgyFact;
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ConversationState, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const EVERYBODY: [PersonMessages; 3] = [
    PersonMessages::AtOnce,
    PersonMessages::NextStep,
    PersonMessages::AfterTurn,
];

/// The app itself says `words`.
fn tell(lab: &mut Lab, words: &str) {
    let key = words.replace([' ', '.'], "-");
    let taken = lab.talk.next_step(&key, words, Vec::new());
    taken.expect("taken");
    lab.agy.serve(&mut lab.talk);
}

/// The person says `words` for the turn that runs.
fn say(lab: &mut Lab, words: &str) {
    lab.talk.send_into_turn(words).expect("taken");
    lab.agy.serve(&mut lab.talk);
}

fn queue(lab: &mut Lab) -> Vec<String> {
    let mut picture = lab.talk.picture();
    picture.retain(|line| line.starts_with("queued "));
    picture
}

/// Whatever runs comes to its end, and what goes next with it.
fn finish(lab: &mut Lab) {
    for _ in 0..6 {
        if lab.agy.has_call() {
            lab.agy.is_done(&mut lab.talk, "fine");
        }
        if lab.agy.is_running() {
            lab.reply("Fine.");
        }
    }
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// Two programs were gone before anybody heard a word of what was sent last.
fn goes_in_vain(lab: &mut Lab) {
    for is_last in [false, true] {
        lab.talk.take_sent();
        lab.agy.dies();
        lab.talk.fact(AgyFact::RelayOpened);
        if !is_last {
            lab.agy.opens(&mut lab.talk);
        }
    }
    lab.agy.serve(&mut lab.talk);
}

/// The person chooses another mode, and `agy` will not be set to it once the turn is over.
fn refuses_mode(lab: &mut Lab) {
    lab.talk.set_mode("plan").expect("a choice");
    lab.agy.refuses_modes = true;
    lab.agy.is_done(&mut lab.talk, "fine");
    lab.reply("Done.");
    lab.agy.refuses_modes = false;
}

#[test]
fn the_apps_own_go_while_one_of_the_persons_waits() {
    for person in EVERYBODY {
        for way in ["picture", "in vain", "in vain with one in line"] {
            let mut lab = Lab::of(person);
            lab.turn("Go.", "Done.");
            if way == "picture" {
                lab.agy.refuses_pictures = true;
                let taken = lab.talk.send_as("x", "Look.", vec![image("img-1")]);
                taken.expect("taken");
                lab.agy.serve(&mut lab.talk);
            } else {
                lab.talk.send("Look.").expect("taken");
                if way == "in vain with one in line" {
                    let taken = lab.talk.next_step("first", "News 0.", Vec::new());
                    taken.expect("taken");
                }
                goes_in_vain(&mut lab);
            }
            finish(&mut lab);
            for news in ["News 1.", "News 2."] {
                tell(&mut lab, news);
                finish(&mut lab);
                assert_eq!(lab.agy.asked().last(), Some(&news), "{person:?} {way}");
            }
            assert_eq!(lab.talk.viewer.queue.len(), 1, "{person:?} {way}");
            assert!(lab.talk.viewer.queue[0].is_failed, "{person:?} {way}");
        }
    }
}

/// The turn was stopped for it, and it does not go after all.
#[test]
fn a_picture_that_is_refused_keeps_nothing_of_the_apps_own() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.send("Go.");
    lab.agy.calls(&mut lab.talk, "make", false);
    lab.agy.turns_down(u32::MAX);
    tell(&mut lab, "News.");
    lab.agy.refuses_pictures = true;
    let taken = lab.talk.send_as("x", "Look.", vec![image("img-1")]);
    taken.expect("taken");
    lab.talk.command(json!({ "kind": "retry" })).expect("now");
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    finish(&mut lab);
    assert_eq!(lab.agy.asked(), ["Go.", "News."]);
    assert_eq!(queue(&mut lab).len(), 1);
}

/// They were to go in a mode that is none now, and would go in one that asks less.
#[test]
fn with_one_taken_back_the_others_wait_for_the_person_as_before() {
    for person in EVERYBODY {
        for is_unguarded in [false, true] {
            let mut lab = Lab::of(person);
            if is_unguarded {
                lab.talk.set_mode("plan").expect("a choice");
                lab.agy.serve(&mut lab.talk);
            }
            lab.send("Go.");
            lab.agy.calls(&mut lab.talk, "make", false);
            if is_unguarded {
                lab.talk.send_into_turn("One.").expect("taken");
                lab.talk.send_into_turn("Two.").expect("taken");
                let sent = lab.talk.take_sent().pop().expect("a message");
                lab.talk.refuse(&sent["id"], UNGUARDED, "not guarded");
            } else {
                lab.agy.turns_down(u32::MAX);
                say(&mut lab, "One.");
                say(&mut lab, "Two.");
                refuses_mode(&mut lab);
                lab.agy.turns_down(0);
                tell(&mut lab, "News.");
                lab.agy.calls(&mut lab.talk, "make", false);
            }
            let heard = lab.agy.asked().len();
            assert!(lab.agy.is_running());
            let entry = lab.talk.viewer.queue[0].id.clone();
            let taken = json!({ "kind": "unqueue", "entry": entry });
            lab.talk.command(taken).expect("taken back");
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            let case = format!("{person:?} {is_unguarded}");
            assert_eq!(queue(&mut lab), ["queued Two. failed"], "{case}");
            assert_eq!(lab.agy.asked().len(), heard, "{case}");
            lab.talk.command(json!({ "kind": "retry" })).expect("sent");
            lab.agy.serve(&mut lab.talk);
            assert_eq!(lab.agy.asked().last(), Some(&"Two."), "{case}");
        }
    }
}

/// The app was started anew: they wait there as well, and what the app itself says goes, before
/// and after.
#[test]
fn what_waits_for_the_person_keeps_nothing_with_another_engine_either() {
    for person in EVERYBODY {
        for is_picture in [false, true] {
            let mut lab = Lab::of(person);
            lab.send("Go.");
            if is_picture {
                lab.reply("Done.");
                lab.agy.refuses_pictures = true;
                let taken = lab.talk.send_as("x", "One.", vec![image("img-1")]);
                taken.expect("taken");
                lab.agy.serve(&mut lab.talk);
                lab.agy.refuses_pictures = false;
            } else {
                lab.agy.calls(&mut lab.talk, "make", false);
                lab.agy.turns_down(u32::MAX);
                say(&mut lab, "One.");
                say(&mut lab, "Two.");
                refuses_mode(&mut lab);
                lab.agy.turns_down(0);
            }
            let case = format!("{person:?} {is_picture}");
            let waits = queue(&mut lab);
            assert_eq!(waits.len(), if is_picture { 1 } else { 2 }, "{case}");
            lab.talk.config.mode = lab.talk.engine.chat_controls().mode;
            let mut lab = lab.taken_up();
            finish(&mut lab);
            assert_eq!(queue(&mut lab), waits, "{case}");
            for news in ["News 1.", "News 2."] {
                tell(&mut lab, news);
                finish(&mut lab);
                assert_eq!(lab.agy.asked().last(), Some(&news), "{case}");
                assert_eq!(queue(&mut lab), waits, "{case}");
            }
            lab.talk.command(json!({ "kind": "retry" })).expect("sent");
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            let together = if is_picture { "One." } else { "One.\n\nTwo." };
            assert_eq!(lab.agy.asked().last(), Some(&together), "{case}");
            assert_eq!(queue(&mut lab), Vec::<String>::new(), "{case}");
        }
    }
}

/// What the person says next goes behind the one that waits, which was for the turn as well.
#[test]
fn the_one_that_waits_is_heard_before_what_is_said_since() {
    for person in EVERYBODY {
        for is_unguarded in [false, true] {
            let mut lab = Lab::of(person);
            if is_unguarded {
                lab.talk.set_mode("plan").expect("a choice");
                lab.agy.serve(&mut lab.talk);
            }
            lab.send("Go.");
            lab.agy.calls(&mut lab.talk, "make", false);
            lab.talk.send_into_turn("Red.").expect("taken");
            if is_unguarded {
                let sent = lab.talk.take_sent().pop().expect("a message");
                lab.talk.refuse(&sent["id"], UNGUARDED, "not guarded");
            } else {
                goes_in_vain(&mut lab);
                finish(&mut lab);
                tell(&mut lab, "News.");
                lab.agy.calls(&mut lab.talk, "make", false);
            }
            say(&mut lab, "Blue.");
            finish(&mut lab);
            let heard = lab.agy.asked().join("\n\n");
            let place = |words: &str| heard.rfind(words).expect(words);
            assert!(
                place("Red.") < place("Blue."),
                "{person:?} {is_unguarded}: {heard}"
            );
            assert_eq!(queue(&mut lab), Vec::<String>::new());
        }
    }
}

/// The program was gone before it read the message that was stopped.
#[test]
fn what_is_said_behind_a_stop_goes_once_a_program_is_there() {
    for person in EVERYBODY {
        for is_apps in [false, true] {
            let mut lab = Lab::of(person);
            lab.turn("Go.", "Done.");
            if is_apps {
                lab.agy.is_written_beside("There.", "Two.");
                let taken = lab.talk.next_step("news", "News.", Vec::new());
                taken.expect("taken");
                lab.is_given_nothing();
            } else {
                lab.talk.send("First.").expect("taken");
                lab.talk.take_sent();
                lab.agy.dies();
                lab.talk.fact(AgyFact::RelayLost);
            }
            lab.talk.stop().expect("a stop");
            lab.talk.send("Second.").expect("taken");
            lab.talk.fact(AgyFact::RelayOpened);
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            let case = format!("{person:?} {is_apps}");
            let asked = lab.agy.asked();
            let heard = |words: &str| {
                let parts = asked.iter().flat_map(|text| text.split("\n\n"));
                parts.filter(|part| *part == words).count()
            };
            assert_eq!(heard("Second."), 1, "{case}: {asked:?}");
            assert_eq!(heard("News."), usize::from(is_apps), "{case}: {asked:?}");
            assert_eq!(heard("First."), 0, "{case}: {asked:?}");
            assert_eq!(queue(&mut lab), Vec::<String>::new(), "{case}");
        }
    }
}

/// One of them went in vain, and with that taken back the others go: as what they were, before
/// what is said since.
#[test]
fn with_one_taken_back_that_went_in_vain_the_others_go_in_their_order() {
    for person in EVERYBODY {
        let mut lab = Lab::of(person);
        lab.turn("Go.", "Done.");
        lab.talk.send("Never mind.").expect("taken");
        lab.talk.send_into_turn("Red.").expect("taken");
        goes_in_vain(&mut lab);
        assert_eq!(lab.talk.viewer.queue.len(), 2, "{person:?}");
        tell(&mut lab, "News.");
        let entry = lab.talk.viewer.queue[0].id.clone();
        let taken = json!({ "kind": "unqueue", "entry": entry });
        lab.talk.command(taken).expect("taken back");
        say(&mut lab, "Blue.");
        finish(&mut lab);
        let heard = lab.agy.asked()[1..].join("\n\n");
        assert_eq!(heard, "News.\n\nRed.\n\nBlue.", "{person:?}");
    }
}

/// The person stopped what the app itself said, and what they say next does not go: that waits,
/// and the app's own had its word.
#[test]
fn what_was_stopped_goes_though_the_persons_next_word_does_not() {
    for person in EVERYBODY {
        let mut lab = Lab::of(person);
        lab.turn("Go.", "Done.");
        lab.agy.is_written_beside("There.", "Two.");
        let taken = lab.talk.next_step("news", "News.", Vec::new());
        taken.expect("taken");
        lab.is_given_nothing();
        lab.talk.stop().expect("a stop");
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.agy.asked().last(), Some(&"There."), "{person:?}");
        lab.agy.refuses_pictures = true;
        let taken = lab.talk.send_as("x", "Look.", vec![image("img-1")]);
        taken.expect("taken");
        lab.agy.serve(&mut lab.talk);
        finish(&mut lab);
        assert_eq!(lab.agy.asked().last(), Some(&"News."), "{person:?}");
        assert_eq!(queue(&mut lab).len(), 1, "{person:?}");
    }
}

/// A conversation that plans, where nothing guards that or nobody can tell.
fn plans(person: PersonMessages) -> Lab {
    let mut lab = Lab::of(person);
    lab.talk.set_mode("plan").expect("a choice");
    lab.agy.serve(&mut lab.talk);
    lab.turn("Go.", "Done.");
    lab
}

fn is_unguarded(lab: &mut Lab, code: Option<i64>) {
    lab.agy.unguarded = code;
    lab.talk.is_guarded = (code != Some(UNSURE)).then_some(code.is_none());
}

/// Every message `agy` took, one behind the other.
fn heard(lab: &Lab) -> Vec<String> {
    let asked = lab.agy.asked().join("\n\n");
    asked.split("\n\n").map(str::to_owned).collect()
}

/// What the app itself says is turned down: it goes with whatever is said next, by the person or
/// by the app, and nobody has to send it again.
#[test]
fn what_the_app_says_for_a_plan_waits_for_no_button() {
    for person in EVERYBODY {
        for code in [UNGUARDED, UNSURE] {
            for (is_into_turn, is_persons) in
                [(false, false), (false, true), (true, false), (true, true)]
            {
                let mut lab = plans(person);
                if is_into_turn {
                    lab.send("Work.");
                    lab.agy.calls(&mut lab.talk, "make", false);
                }
                is_unguarded(&mut lab, Some(code));
                tell(&mut lab, "News.");
                let case = format!("{person:?} {code} {is_into_turn} {is_persons}");
                assert!(!heard(&lab).contains(&"News.".to_owned()), "{case}");
                is_unguarded(&mut lab, None);
                if is_persons {
                    say(&mut lab, "Hello.");
                } else {
                    tell(&mut lab, "More.");
                    if is_into_turn && code == UNSURE {
                        // The other one goes as that is read.
                        assert_eq!(heard(&lab)[2..], ["News."], "{case}");
                    }
                }
                finish(&mut lab);
                lab.agy.serve(&mut lab.talk);
                finish(&mut lab);
                let mut last = heard(&lab).split_off(if is_into_turn { 2 } else { 1 });
                last.sort_unstable();
                let next = if is_persons { "Hello." } else { "More." };
                let mut expected = ["News.", next];
                expected.sort_unstable();
                assert_eq!(last, expected, "{case}");
                assert_eq!(lab.talk.viewer.queue, [], "{case}");
            }
        }
    }
}

/// The person said that it goes on without the plugin, and the turn still plans: the app's own is
/// not tried again and again, and goes as soon as the next one begins.
#[test]
fn what_the_app_says_waits_for_the_end_of_a_turn_that_plans() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.send("Work.");
        lab.agy.calls(&mut lab.talk, "make", false);
        is_unguarded(&mut lab, Some(UNGUARDED));
        tell(&mut lab, "News.");
        assert_eq!(lab.agy.refused_plans(), 1, "{person:?}");
        // They have heard of it, and say something for later.
        lab.talk.send("/goal Next.").expect("taken");
        lab.agy.serve(&mut lab.talk);
        for count in 1..=3 {
            tell(&mut lab, &format!("News {count}."));
        }
        assert!(lab.agy.refused_plans() < 8, "{person:?}");
        assert_eq!(heard(&lab), ["Go.", "Work."], "{person:?}");
        finish(&mut lab);
        lab.agy.serve(&mut lab.talk);
        finish(&mut lab);
        assert_eq!(heard(&lab).len(), 7, "{person:?} {:?}", heard(&lab));
        assert_eq!(lab.talk.viewer.queue, [], "{person:?}");
    }
}

/// The relay looks for seconds before it turns it down: by then it must not stand in the
/// conversation as one that failed, which nobody would send again.
#[test]
fn what_the_app_says_is_not_gone_where_it_is_turned_down_late() {
    for person in EVERYBODY {
        for (code, is_persons) in [
            (UNGUARDED, false),
            (UNGUARDED, true),
            (UNSURE, false),
            (UNSURE, true),
        ] {
            let mut lab = plans(person);
            is_unguarded(&mut lab, Some(code));
            let taken = lab.talk.next_step("news", "News.", Vec::new());
            taken.expect("taken");
            lab.talk.advance(6_000);
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {code} {is_persons}");
            assert_eq!(lab.agy.refused_plans(), 1, "{case}");
            assert_eq!(lab.talk.state(), ConversationState::Idle, "{case}");
            assert_eq!(lab.talk.viewer.queue.len(), 1, "{case}");
            is_unguarded(&mut lab, None);
            if is_persons {
                say(&mut lab, "Hello.");
            } else {
                tell(&mut lab, "More.");
            }
            finish(&mut lab);
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            let news = heard(&lab);
            let news = news.iter().filter(|words| *words == "News.");
            assert_eq!(news.count(), 1, "{case}");
            assert_eq!(lab.talk.viewer.queue, [], "{case}");
            let rows = lab.rows();
            let news = rows.iter().filter(|row| row.contains("News."));
            assert_eq!(news.count(), 1, "{case} {rows:#?}");
        }
    }
}

fn hours_pass(lab: &mut Lab, hours: i64) {
    for _ in 0..hours * 30 {
        lab.talk.advance(120_000);
        lab.agy.serve(&mut lab.talk);
    }
}

/// Nobody could tell, and nobody says anything more: it goes by itself, as the turn that ran is
/// over or in a while, and is told of once however often it was tried.
#[test]
fn what_the_app_says_goes_by_itself_once_somebody_can_tell() {
    for person in EVERYBODY {
        for (is_into_turn, tries) in [(false, 1), (false, 4), (true, 1), (true, 4)] {
            let mut lab = plans(person);
            if is_into_turn {
                lab.send("Work.");
                lab.agy.calls(&mut lab.talk, "make", false);
            }
            is_unguarded(&mut lab, Some(UNSURE));
            let taken = lab.talk.next_step("news", "News.", Vec::new());
            taken.expect("taken");
            lab.talk.advance(5_000);
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {is_into_turn} {tries}");
            for count in 1..tries {
                assert_eq!(lab.agy.refused_plans(), count, "{case}");
                lab.talk.advance(61_000);
                lab.agy.serve(&mut lab.talk);
            }
            assert_eq!(lab.agy.refused_plans(), tries, "{case}");
            let told = lab.talk.picture();
            let told = told
                .iter()
                .filter(|line| line.contains("agy_plugin_unsure"));
            assert_eq!(told.count(), 1, "{case}");
            is_unguarded(&mut lab, None);
            if is_into_turn {
                finish(&mut lab);
            } else {
                lab.talk.advance(50_000);
                lab.agy.serve(&mut lab.talk);
                assert!(!heard(&lab).contains(&"News.".to_owned()), "{case}");
                lab.talk.advance(15_000);
            }
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            assert_eq!(heard(&lab).last().expect("one"), "News.", "{case}");
            assert_eq!(lab.talk.viewer.queue, [], "{case}");
        }
    }
}

/// The person stopped the conversation, or nothing guards the plan for sure: it waits for their
/// word, for as long as that takes.
#[test]
fn what_the_app_says_waits_where_the_person_has_the_word() {
    for person in EVERYBODY {
        for way in ["stop", "stop at once", "stop the turn", "unguarded"] {
            let mut lab = plans(person);
            let code = if way == "unguarded" {
                UNGUARDED
            } else {
                UNSURE
            };
            if way == "stop the turn" {
                lab.send("Work.");
                lab.agy.calls(&mut lab.talk, "make", false);
            }
            is_unguarded(&mut lab, Some(code));
            let taken = lab.talk.next_step("news", "News.", Vec::new());
            taken.expect("taken");
            if way == "stop at once" || way == "stop the turn" {
                lab.talk.stop().expect("a stop");
            }
            lab.agy.serve(&mut lab.talk);
            if way == "stop" {
                lab.talk.stop().expect("a stop");
                lab.agy.serve(&mut lab.talk);
            }
            is_unguarded(&mut lab, None);
            hours_pass(&mut lab, 2);
            let case = format!("{person:?} {way}");
            assert!(!heard(&lab).contains(&"News.".to_owned()), "{case}");
            assert_eq!(lab.agy.refused_plans(), 1, "{case}");
            assert_eq!(lab.talk.next_timer(), None, "{case}");
            say(&mut lab, "Hello.");
            finish(&mut lab);
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            assert!(heard(&lab).contains(&"News.".to_owned()), "{case}");
        }
    }
}

/// They stopped the turn, said something, and took that back before `agy` had answered the stop:
/// the stop is the last they said.
#[test]
fn what_is_taken_back_behind_a_stop_is_no_word() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.send("Work.");
        lab.agy.calls(&mut lab.talk, "make", false);
        let news = lab.talk.next_step("news", "News.", Vec::new());
        news.expect("taken");
        lab.talk.stop().expect("a stop");
        lab.talk.send("Now.").expect("taken");
        let sent = lab.talk.sent.iter();
        let sent = sent.filter(|line| line["method"] == "session/prompt");
        let ids: Vec<Value> = sent.map(|line| line["id"].clone()).collect();
        let [.., work, news] = &ids[..] else {
            panic!("two messages: {ids:?}");
        };
        lab.talk
            .refuse(news, UNSURE, "It could not be told in time.");
        let mut queue = lab.talk.viewer.queue.iter();
        let now = queue.find(|entry| entry.text == "Now.").expect("it waits");
        let unqueue = json!({ "kind": "unqueue", "entry": now.id });
        lab.talk.command(unqueue).expect("taken back");
        let cancelled = json!({ "stopReason": "cancelled" });
        lab.talk.answer(work, cancelled);
        lab.talk.advance(7_200_000);
        assert_eq!(lab.talk.prompts().len(), ids.len(), "{person:?}");
        lab.talk.send("Hello.").expect("taken");
        assert!(lab.talk.prompts().len() > ids.len(), "{person:?}");
    }
}

/// The turn was stopped for a message of the person's, which goes first. What the app itself says
/// goes behind that, whatever becomes of it.
#[test]
fn the_apps_own_go_behind_the_message_a_turn_was_stopped_for() {
    for words in ["Now.", "/goal Now."] {
        for way in ["answer", "nothing", "error", "gone", "gone unread"] {
            let mut lab = Lab::of(PersonMessages::AtOnce);
            lab.send("Work.");
            lab.agy.calls(&mut lab.talk, "make", false);
            lab.agy.turns_down(u32::MAX);
            tell(&mut lab, "News.");
            lab.agy.turns_down(0);
            lab.talk.send_now(words).expect("taken");
            let is_unread = way == "gone unread";
            if !is_unread {
                lab.agy.serve(&mut lab.talk);
                assert_eq!(lab.agy.asked().last(), Some(&words), "{way}");
            }
            match way {
                "answer" => lab.reply("Yes."),
                "nothing" => lab.agy.ends(&mut lab.talk),
                "error" => {
                    let error = "the moon is in the way";
                    lab.agy.fails(&mut lab.talk, error, false);
                }
                _ => {
                    lab.talk.fact(AgyFact::RelayLost);
                    lab = lab.reopened();
                }
            }
            for _ in 0..3 {
                lab.talk.advance(2_000);
                lab.agy.serve(&mut lab.talk);
                finish(&mut lab);
            }
            let heard = heard(&lab);
            let place = |words: &str| heard.iter().position(|one| one == words);
            assert!(place("News.").is_some(), "{words} {way} {heard:?}");
            assert!(place(words) < place("News."), "{words} {way} {heard:?}");
            assert_eq!(lab.talk.viewer.queue, [], "{words} {way}");
        }
    }
}

/// The conversation plans no more as the plugin was off, and then nobody can tell: that is looked
/// at again in a while, as nobody may be there to say a word.
#[test]
fn it_is_looked_at_again_whether_the_conversation_may_plan() {
    for person in EVERYBODY {
        for has_red in [false, true] {
            let mut lab = plans(person);
            is_unguarded(&mut lab, Some(UNGUARDED));
            tell(&mut lab, "News.");
            assert!(lab.talk.engine.has_plan_given_way(), "{person:?}");
            is_unguarded(&mut lab, Some(UNSURE));
            if has_red {
                // It stands before the other, and waits for the person as nobody can tell.
                say(&mut lab, "Red.");
            } else {
                lab.talk.fact(AgyFact::RelayLost);
                lab = lab.reopened();
                tell(&mut lab, "More.");
            }
            let case = format!("{person:?} {has_red}");
            assert_eq!(heard(&lab), ["Go."], "{case}");
            is_unguarded(&mut lab, None);
            for _ in 0..3 {
                lab.talk.advance(61_000);
                lab.agy.serve(&mut lab.talk);
                finish(&mut lab);
            }
            assert!(heard(&lab).contains(&"News.".to_owned()), "{case}");
            assert!(!heard(&lab).contains(&"Red.".to_owned()), "{case}");
            let mode = lab.talk.engine.chat_controls().mode;
            assert_eq!(mode, Some(PermissionModeId::Plan), "{case}");
            assert_eq!(queue(&mut lab).len(), usize::from(has_red), "{case}");
        }
    }
}

/// The person said that it goes without the plugin. For a moment nobody could tell, and then it is
/// off for sure: they need not say so again for what the app itself says.
#[test]
fn a_word_holds_though_nobody_could_tell_for_a_moment() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        is_unguarded(&mut lab, Some(UNGUARDED));
        say(&mut lab, "Red.");
        lab.talk.command(json!({ "kind": "retry" })).expect("sent");
        lab.agy.serve(&mut lab.talk);
        finish(&mut lab);
        assert_eq!(heard(&lab), ["Go.", "Red."], "{person:?}");
        is_unguarded(&mut lab, Some(UNSURE));
        tell(&mut lab, "News.");
        assert_eq!(heard(&lab), ["Go.", "Red."], "{person:?}");
        is_unguarded(&mut lab, Some(UNGUARDED));
        lab.talk.advance(61_000);
        lab.agy.serve(&mut lab.talk);
        finish(&mut lab);
        assert_eq!(heard(&lab), ["Go.", "Red.", "News."], "{person:?}");
    }
}

/// Nothing guards a plan, and `agy` would not leave the mode for it, also not `again` at the
/// person's word. With their next one it is asked once more, and that holds though the program is
/// another one by then, of which the app hears once more that the plugin is off.
#[test]
fn a_word_holds_with_another_program_too() {
    for person in EVERYBODY {
        for (again, is_other) in [(0, false), (0, true), (1, false), (1, true), (2, true)] {
            let mut lab = plans(person);
            is_unguarded(&mut lab, Some(UNGUARDED));
            lab.agy.refuses_modes = true;
            say(&mut lab, "Red.");
            for _ in 0..again {
                lab.talk.command(json!({ "kind": "retry" })).expect("sent");
                lab.agy.serve(&mut lab.talk);
            }
            lab.agy.refuses_modes = false;
            let turned_down = lab.agy.refused_for_sure();
            let case = format!("{person:?} {again} {is_other}");
            assert_eq!(heard(&lab), ["Go."], "{case}");
            lab.talk.command(json!({ "kind": "retry" })).expect("sent");
            if is_other {
                lab.agy.dies();
                lab.talk.take_sent();
                lab.talk.fact(AgyFact::PluginOff(true));
                lab = lab.with(|talk| talk);
            }
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            tell(&mut lab, "News.");
            finish(&mut lab);
            assert_eq!(heard(&lab), ["Go.", "Red.", "News."], "{case}");
            assert_eq!(lab.agy.refused_for_sure(), turned_down, "{case}");
            assert!(queue(&mut lab).is_empty(), "{case}");
        }
    }
}

/// `agy` says nothing for so long that it is taken not to plan, and then it does. What the app
/// itself says is planned, or waits for the person where nothing guards that: it is not asked for
/// over and over, nor in another mode.
#[test]
fn a_mode_that_is_taken_late_is_the_persons_choice_still() {
    for person in EVERYBODY {
        for (code, is_other) in [
            (None, false),
            (None, true),
            (Some(UNGUARDED), false),
            (Some(UNGUARDED), true),
            (Some(UNSURE), false),
        ] {
            let mut lab = Lab::of(person);
            lab.turn("Go.", "Done.");
            is_unguarded(&mut lab, code);
            lab.talk.set_mode("plan").expect("a choice");
            lab.talk.advance(31_000);
            if is_other {
                lab = lab.reopened();
            }
            let taken = lab.talk.next_step("news", "News.", Vec::new());
            taken.expect("taken");
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {code:?} {is_other}");
            let has_gone = code.is_none();
            let expected: &[&str] = if has_gone {
                &["Go.", "News."]
            } else {
                &["Go."]
            };
            assert_eq!(heard(&lab), expected, "{case}");
            assert!(lab.agy.refused_plans() <= 1, "{case}");
            if has_gone {
                finish(&mut lab);
                let mode = lab.talk.engine.chat_controls().mode;
                assert_eq!(mode, Some(PermissionModeId::Plan), "{case}");
            } else if code == Some(UNGUARDED) {
                say(&mut lab, "Hello.");
                finish(&mut lab);
                assert!(heard(&lab).contains(&"News.".to_owned()), "{case}");
            }
        }
    }
}

/// `agy` plans, and nobody here knew: what the app itself says is turned down. It is told the mode
/// once more before that goes again, a while later.
#[test]
fn what_is_turned_down_in_another_mode_is_not_asked_over_and_over() {
    for person in EVERYBODY {
        let mut lab = Lab::of(person);
        lab.turn("Go.", "Done.");
        lab.talk.take_sent();
        // With a picture it may be turned down before it stands in the conversation.
        let taken = lab.talk.next_step("news", "News.", vec![image("one")]);
        taken.expect("taken");
        let sent = lab.talk.take_sent();
        let [prompt] = &sent[..] else {
            panic!("one message: {sent:?}");
        };
        lab.talk.refuse(&prompt["id"], UNGUARDED, "not guarded");
        let sent = lab.talk.take_sent();
        let methods: Vec<&Value> = sent.iter().map(|line| &line["method"]).collect();
        assert_eq!(methods, ["session/set_mode"], "{person:?}");
        assert_eq!(sent[0]["params"]["modeId"], "default", "{person:?}");
        lab.talk.answer(&sent[0]["id"], json!({}));
        lab.talk.advance(30_000);
        assert_eq!(lab.talk.take_sent(), [Value::Null; 0], "{person:?}");
        lab.talk.advance(31_000);
        assert_eq!(lab.talk.prompts().last().expect("one"), "News.");
        assert_eq!(lab.talk.take_sent().len(), 1, "{person:?}");
    }
}

/// Nothing guards a plan, and the person chooses another mode: what the app itself says goes in
/// that, and theirs waits until they send it again.
#[test]
fn what_the_app_says_goes_in_the_mode_the_person_chooses() {
    for person in EVERYBODY {
        for has_red in [false, true] {
            let mut lab = plans(person);
            lab.send("Work.");
            lab.agy.calls(&mut lab.talk, "make", false);
            is_unguarded(&mut lab, Some(UNGUARDED));
            if has_red {
                say(&mut lab, "Red.");
            }
            tell(&mut lab, "News.");
            finish(&mut lab);
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {has_red}");
            assert_eq!(heard(&lab), ["Go.", "Work."], "{case}");
            lab.talk.set_mode("acceptEdits").expect("a choice");
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            assert_eq!(heard(&lab), ["Go.", "Work.", "News."], "{case}");
            assert_eq!(queue(&mut lab).len(), usize::from(has_red), "{case}");
        }
    }
}

/// It was given nothing, and was to go once more. The plugin is off by then, and the person
/// chooses another mode, which is no word on this one.
#[test]
fn what_was_to_go_once_more_goes_in_no_mode_chosen_since() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.agy.is_written_beside("There.", "Two.");
        lab.talk.send("Red.").expect("taken");
        lab.is_given_nothing();
        is_unguarded(&mut lab, Some(UNGUARDED));
        lab.talk.fact(AgyFact::PluginOff(true));
        lab.talk.set_mode("acceptEdits").expect("a choice");
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        hours_pass(&mut lab, 1);
        assert!(!heard(&lab).contains(&"Red.".to_owned()), "{person:?}");
        assert_eq!(queue(&mut lab), ["queued Red. failed"], "{person:?}");
        lab.talk.command(json!({ "kind": "retry" })).expect("sent");
        lab.agy.serve(&mut lab.talk);
        finish(&mut lab);
        assert!(heard(&lab).contains(&"Red.".to_owned()), "{person:?}");
    }
}

/// They stopped the turn and said something at once, before `agy` had answered the stop: that is
/// their next word, whatever becomes of it.
#[test]
fn what_is_said_right_behind_a_stop_is_the_next_word() {
    for person in EVERYBODY {
        for is_gone in [false, true] {
            let mut lab = Lab::of(person);
            lab.send("Work.");
            lab.agy.calls(&mut lab.talk, "make", false);
            lab.agy.turns_down(u32::MAX);
            tell(&mut lab, "News.");
            lab.agy.turns_down(0);
            lab.talk.stop().expect("a stop");
            lab.talk.send("Now.").expect("taken");
            lab.agy.serve(&mut lab.talk);
            if is_gone {
                lab.talk.fact(AgyFact::RelayLost);
                lab = lab.reopened();
            } else {
                lab.agy.ends(&mut lab.talk);
            }
            for _ in 0..2 {
                lab.talk.advance(2_000);
                lab.agy.serve(&mut lab.talk);
                finish(&mut lab);
            }
            let case = format!("{person:?} {is_gone}");
            let expected = if person == PersonMessages::AfterTurn {
                // The app's own stands before what waits for a turn's end.
                ["Work.", "News.", "Now."]
            } else {
                ["Work.", "Now.", "News."]
            };
            assert_eq!(heard(&lab), expected, "{case}");
            assert_eq!(lab.talk.viewer.queue, [], "{case}");
        }
    }
}

/// The computer slept for a night: it is tried once as that is over.
#[test]
fn a_night_is_no_reason_to_try_again_and_again() {
    let mut lab = plans(PersonMessages::AtOnce);
    is_unguarded(&mut lab, Some(UNSURE));
    tell(&mut lab, "News.");
    lab.talk.advance(8 * 3_600_000);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.refused_plans(), 2);
    lab.talk.advance(30_000);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.refused_plans(), 2);
}

/// The app is started anew meanwhile, once or twice: nobody knows then whose it was, and it goes
/// by itself all the same, in the mode for plans alone.
#[test]
fn what_nobody_could_tell_of_goes_with_another_engine_too() {
    for person in EVERYBODY {
        for (starts, is_mode_chosen) in [(1, false), (2, false), (2, true)] {
            let mut lab = plans(person);
            is_unguarded(&mut lab, Some(UNSURE));
            tell(&mut lab, "News.");
            for start in 0..starts {
                if is_mode_chosen && start == 1 {
                    lab.talk.set_mode("acceptEdits").expect("a choice");
                    lab.agy.serve(&mut lab.talk);
                }
                lab.talk.config.mode = lab.talk.engine.chat_controls().mode;
                lab = lab.taken_up();
                lab.talk.is_guarded = None;
                lab.agy.serve(&mut lab.talk);
            }
            is_unguarded(&mut lab, None);
            hours_pass(&mut lab, 1);
            finish(&mut lab);
            let case = format!("{person:?} {starts} {is_mode_chosen}");
            let has_gone = heard(&lab).contains(&"News.".to_owned());
            assert_eq!(has_gone, !is_mode_chosen, "{case}");
            assert_eq!(lab.talk.viewer.queue.is_empty(), has_gone, "{case}");
        }
    }
}

/// The app was started anew while something of its own waited, and nobody knows then whose it was:
/// that is not gone either.
#[test]
fn what_waited_with_another_engine_is_not_gone_where_it_is_turned_down_late() {
    for person in EVERYBODY {
        for code in [UNGUARDED, UNSURE] {
            let mut lab = plans(person);
            lab.send("Work.");
            lab.agy.calls(&mut lab.talk, "make", false);
            lab.agy.turns_down(u32::MAX);
            tell(&mut lab, "News.");
            assert_eq!(lab.agy.turned_down(), ["News."], "{person:?}");
            lab.agy.turns_down(0);
            lab.agy.unguarded = Some(code);
            lab.talk.config.mode = Some(PermissionModeId::Plan);
            lab.agy.dies();
            let mut talk = lab.talk.taken_up();
            talk.is_guarded = (code != UNSURE).then_some(false);
            talk.fact(AgyFact::RelayOpened);
            let mut lab = Lab { talk, agy: lab.agy };
            lab.agy.opens_first(&mut lab.talk);
            lab.talk.advance(6_000);
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {code}");
            assert!(lab.agy.refused_plans() > 0, "{case}");
            assert_eq!(lab.agy.not_sent, Vec::<String>::new(), "{case}");
            assert_eq!(lab.talk.viewer.queue.len(), 1, "{case}");
        }
    }
}

/// It stood there already as the program was gone, and the next one is to plan it.
#[test]
fn what_goes_once_more_is_not_gone_where_it_is_turned_down() {
    for person in EVERYBODY {
        for late in [0, 6_000] {
            let mut lab = Lab::of(person);
            lab.turn("Go.", "Done.");
            let taken = lab.talk.next_step("news", "News.", Vec::new());
            taken.expect("taken");
            lab.talk.set_mode("plan").expect("a choice");
            is_unguarded(&mut lab, Some(UNSURE));
            lab.talk.fact(AgyFact::RelayLost);
            lab.talk.take_sent();
            lab.agy.dies();
            lab.talk.fact(AgyFact::RelayOpened);
            lab.agy.opens_first(&mut lab.talk);
            lab.talk.advance(late);
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {late}");
            assert!(lab.agy.refused_plans() > 0, "{case}");
            assert_eq!(lab.agy.not_sent, Vec::<String>::new(), "{case}");
            is_unguarded(&mut lab, None);
            tell(&mut lab, "More.");
            finish(&mut lab);
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
            let news = heard(&lab);
            let news = news.iter().filter(|words| *words == "News.");
            assert_eq!(news.count(), 1, "{case}");
        }
    }
}

/// Theirs stands there as one that did not go: the same words said in a terminal since are another
/// message, also as the conversation is read again.
#[test]
fn what_the_person_said_is_not_taken_for_the_same_words_said_elsewhere() {
    for person in EVERYBODY {
        for is_picture in [false, true] {
            let mut lab = plans(person);
            let images = if is_picture {
                lab.agy.refuses_pictures = true;
                vec![image("img-1")]
            } else {
                is_unguarded(&mut lab, Some(UNSURE));
                Vec::new()
            };
            let taken = lab.talk.send_as("look", "Look.", images);
            taken.expect("taken");
            lab.talk.advance(6_000);
            lab.agy.serve(&mut lab.talk);
            let case = format!("{person:?} {is_picture}");
            assert_eq!(heard(&lab), ["Go."], "{case}");
            assert_eq!(lab.talk.viewer.queue, [], "{case}");
            is_unguarded(&mut lab, None);
            lab.agy.is_written_beside("Before.", "One.");
            lab.agy.is_written_beside("Look.", "Two.");
            let mut lab = lab.taken_up();
            let rows = lab.rows();
            let place = |words: &str| {
                let place = rows.iter().position(|row| row.contains(words));
                place.unwrap_or_else(|| panic!("{case}: {words} in {rows:#?}"))
            };
            let said = rows.iter().filter(|row| row.contains("> Look."));
            assert_eq!(said.count(), 2, "{case} {rows:#?}");
            assert!(place("> Look.") < place("> Before."), "{case} {rows:#?}");
            assert!(place("said One.") < place("said Two."), "{case} {rows:#?}");
        }
    }
}

/// The person's waits for them, and nothing of the app's for that.
#[test]
fn the_apps_own_go_while_one_for_a_plan_waits() {
    for person in EVERYBODY {
        for is_into_turn in [false, true] {
            let mut lab = plans(person);
            if is_into_turn {
                lab.send("Work.");
                lab.agy.calls(&mut lab.talk, "make", false);
            }
            is_unguarded(&mut lab, Some(UNSURE));
            say(&mut lab, "Red.");
            is_unguarded(&mut lab, None);
            finish(&mut lab);
            let case = format!("{person:?} {is_into_turn}");
            assert_eq!(queue(&mut lab), ["queued Red. failed"], "{case}");
            tell(&mut lab, "News.");
            finish(&mut lab);
            assert_eq!(heard(&lab).last().expect("one"), "News.", "{case}");
            assert_eq!(queue(&mut lab), ["queued Red. failed"], "{case}");
            say(&mut lab, "Blue.");
            finish(&mut lab);
            let heard = heard(&lab);
            assert_eq!(heard[heard.len() - 2..], ["Red.", "Blue."], "{case}");
            assert_eq!(lab.talk.viewer.queue, [], "{case}");
        }
    }
}

/// It was turned down once more as the person said something else: with that taken back the other
/// goes no more by itself than it.
#[test]
fn with_one_for_a_plan_taken_back_the_other_waits_too() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.send("Work.");
        lab.agy.calls(&mut lab.talk, "make", false);
        is_unguarded(&mut lab, Some(UNSURE));
        say(&mut lab, "Red.");
        say(&mut lab, "Blue.");
        assert_eq!(lab.agy.refused_plans(), 2, "{person:?}");
        assert_eq!(lab.talk.viewer.queue.len(), 2, "{person:?}");
        let entry = lab.talk.viewer.queue[0].id.clone();
        let unqueue = json!({ "kind": "unqueue", "entry": entry });
        lab.talk.command(unqueue).expect("taken back");
        is_unguarded(&mut lab, None);
        finish(&mut lab);
        assert_eq!(queue(&mut lab), ["queued Blue. failed"], "{person:?}");
        assert_eq!(heard(&lab), ["Go.", "Work."], "{person:?}");
    }
}

/// The model is called on while the app's own waits for the person's next word: nothing of it goes
/// into that turn, which does not plan.
#[test]
fn a_turn_of_its_own_takes_nothing_that_was_to_be_planned() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.send("Work.");
        lab.agy.calls(&mut lab.talk, "server", false);
        lab.agy.goes_behind(false);
        lab.reply("It runs.");
        lab.talk.advance(2_000);
        is_unguarded(&mut lab, Some(UNGUARDED));
        tell(&mut lab, "News.");
        assert_eq!(lab.agy.refused_plans(), 1, "{person:?}");
        lab.agy.behind_is_done(&mut lab.talk, 0, "bye");
        lab.agy.says(&mut lab.talk, "It is over.");
        assert_eq!(lab.talk.state(), ConversationState::Replying, "{person:?}");
        lab.agy.calls(&mut lab.talk, "make", false);
        tell(&mut lab, "More.");
        finish(&mut lab);
        lab.talk.advance(60_000);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(heard(&lab), ["Go.", "Work."], "{person:?}");
        assert_eq!(lab.talk.viewer.queue.len(), 2, "{person:?}");
        say(&mut lab, "Hello.");
        finish(&mut lab);
        let mut last = heard(&lab).split_off(2);
        last.sort_unstable();
        assert_eq!(last, ["Hello.", "More.", "News."], "{person:?}");
        assert_eq!(lab.talk.viewer.queue, [], "{person:?}");
    }
}

/// The plugin is on again with the next program: the app's own is planned, and needs no word.
#[test]
fn what_the_app_says_is_planned_once_that_is_guarded_again() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        is_unguarded(&mut lab, Some(UNGUARDED));
        tell(&mut lab, "News.");
        assert_eq!(heard(&lab), ["Go."], "{person:?}");
        is_unguarded(&mut lab, None);
        lab.talk.fact(AgyFact::RelayLost);
        lab.talk.fact(AgyFact::PluginOff(false));
        let mut lab = lab.reopened();
        finish(&mut lab);
        assert_eq!(heard(&lab), ["Go.", "News."], "{person:?}");
        assert_eq!(lab.talk.viewer.queue, [], "{person:?}");
    }
}

/// Two wait for the turn's end, and the app's own is turned down for the plan. The person chooses
/// another mode, and takes the first back: the second was to be planned as well.
#[test]
fn what_waited_for_a_plan_goes_in_no_mode_chosen_since() {
    let mut lab = plans(PersonMessages::AfterTurn);
    lab.send("Work.");
    lab.agy.calls(&mut lab.talk, "make", false);
    for words in ["One.", "Two."] {
        lab.talk.send(words).expect("taken");
    }
    is_unguarded(&mut lab, Some(UNGUARDED));
    tell(&mut lab, "News.");
    assert_eq!(lab.agy.refused_plans(), 1);
    lab.talk.set_mode("acceptEdits").expect("a choice");
    let mut waits = lab.talk.viewer.queue.iter();
    let first = waits.find(|entry| entry.text == "One.").expect("it waits");
    let unqueue = json!({ "kind": "unqueue", "entry": first.id });
    lab.talk.command(unqueue).expect("taken back");
    finish(&mut lab);
    lab.agy.serve(&mut lab.talk);
    finish(&mut lab);
    assert!(
        !heard(&lab).contains(&"Two.".to_owned()),
        "{:?}",
        heard(&lab)
    );
    let waits = queue(&mut lab);
    assert!(
        waits.contains(&"queued Two. failed".to_owned()),
        "{waits:?}"
    );
    lab.talk.command(json!({ "kind": "retry" })).expect("sent");
    lab.agy.serve(&mut lab.talk);
    finish(&mut lab);
    assert_eq!(
        heard(&lab).iter().filter(|words| *words == "Two.").count(),
        1
    );
}

/// It was for the turn, which did not take it, and the plugin is off with the next program: what
/// is said since goes behind it.
#[test]
fn what_was_for_the_turn_stays_first_where_a_plan_is_not_guarded() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.send("Work.");
        lab.agy.calls(&mut lab.talk, "make", false);
        lab.agy.turns_down(u32::MAX);
        say(&mut lab, "Red.");
        lab.agy.turns_down(0);
        assert_eq!(lab.agy.turned_down(), ["Red."], "{person:?}");
        is_unguarded(&mut lab, Some(UNGUARDED));
        lab.talk.fact(AgyFact::RelayLost);
        lab.talk.fact(AgyFact::PluginOff(true));
        let mut lab = lab.reopened();
        finish(&mut lab);
        assert_eq!(heard(&lab), ["Go.", "Work."], "{person:?}");
        say(&mut lab, "Blue.");
        finish(&mut lab);
        if !lab.talk.viewer.queue.is_empty() {
            // They hear only now that nothing guards it.
            lab.talk.command(json!({ "kind": "retry" })).expect("sent");
            lab.agy.serve(&mut lab.talk);
            finish(&mut lab);
        }
        assert_eq!(heard(&lab)[2..], ["Red.", "Blue."], "{person:?}");
        assert_eq!(lab.talk.viewer.queue, [], "{person:?}");
    }
}

/// One was refused and taken back, and the program is gone once it read another: that is known
/// again, and goes no second time.
#[test]
fn a_picture_for_a_plan_is_not_taken_for_one_that_was_refused() {
    for person in EVERYBODY {
        let mut lab = plans(person);
        lab.agy.refuses_pictures = true;
        let taken = lab.talk.send_as("x", "", vec![image("img-1")]);
        taken.expect("taken");
        lab.agy.serve(&mut lab.talk);
        lab.agy.refuses_pictures = false;
        let entry = lab.talk.viewer.queue[0].id.clone();
        let unqueue = json!({ "kind": "unqueue", "entry": entry });
        lab.talk.command(unqueue).expect("taken back");
        let taken = lab.talk.send_as("y", "", vec![image("img-2")]);
        taken.expect("taken");
        lab.agy.serve(&mut lab.talk);
        let sent = lab.talk.prompts().len();
        lab.talk.fact(AgyFact::RelayLost);
        let lab = lab.reopened();
        assert_eq!(lab.talk.prompts().len(), sent, "{person:?}");
    }
}

/// The turn was over with an error as the message came, which was turned down for the plan: what
/// the model says to the end of a command is a turn of its own.
#[test]
fn what_the_model_says_next_is_heard_where_a_plan_is_not_guarded() {
    for person in EVERYBODY {
        for code in [UNGUARDED, UNSURE] {
            let mut lab = plans(person);
            lab.send("Work.");
            lab.agy.calls(&mut lab.talk, "server", false);
            lab.agy.goes_behind(false);
            lab.agy.is_woken();
            is_unguarded(&mut lab, Some(code));
            lab.talk.send_into_turn("Red.").expect("taken");
            let error = "the moon is in the way";
            lab.agy.fails(&mut lab.talk, error, false);
            lab.agy.behind_is_done(&mut lab.talk, 0, "bye");
            lab.agy.serve(&mut lab.talk);
            lab.agy.says(&mut lab.talk, "It is over.");
            let case = format!("{person:?} {code}");
            assert_eq!(lab.talk.state(), ConversationState::Replying, "{case}");
            lab.agy.count(&mut lab.talk);
            lab.agy.ends(&mut lab.talk);
            lab.talk.advance(2_000);
            let rows = lab.rows();
            let said = rows.iter().filter(|row| row.ends_with("said It is over."));
            assert_eq!(said.count(), 1, "{case} {rows:#?}");
            assert_eq!(rows.len(), 10, "{case} {rows:#?}");
        }
    }
}

/// The app was started anew while one of these waits: nothing goes in another mode by itself.
#[test]
fn one_for_a_plan_waits_with_another_engine_too() {
    for person in EVERYBODY {
        for (code, is_persons) in [(UNGUARDED, true), (UNSURE, true), (UNGUARDED, false)] {
            let mut lab = plans(person);
            is_unguarded(&mut lab, Some(code));
            if is_persons {
                say(&mut lab, "Red.");
                // They choose another mode, and do not say that it goes in that.
                lab.talk.set_mode("acceptEdits").expect("a choice");
                lab.agy.serve(&mut lab.talk);
            } else {
                tell(&mut lab, "News.");
            }
            let case = format!("{person:?} {code} {is_persons}");
            assert_eq!(heard(&lab), ["Go."], "{case}");
            let has_given_way = lab.talk.engine.has_plan_given_way();
            assert_eq!(has_given_way, !is_persons, "{case}");
            lab.talk.config.mode = if has_given_way {
                Some(PermissionModeId::Plan)
            } else {
                lab.talk.engine.chat_controls().mode
            };
            let is_guarded = lab.talk.is_guarded;
            lab.agy.dies();
            let mut lab = lab.with(|talk| {
                let mut talk = talk.taken_up();
                talk.is_guarded = is_guarded;
                talk.fact(AgyFact::PluginOff(true));
                talk
            });
            finish(&mut lab);
            lab.talk.advance(60_000);
            lab.agy.serve(&mut lab.talk);
            assert_eq!(heard(&lab), ["Go."], "{case}");
            assert_eq!(lab.talk.viewer.queue.len(), 1, "{case}");
            say(&mut lab, "Blue.");
            finish(&mut lab);
            let mut last = heard(&lab).split_off(1);
            last.sort_unstable();
            let first = if is_persons { "Red." } else { "News." };
            assert_eq!(last, ["Blue.", first], "{case}");
        }
    }
}

/// `agy` keeps nothing of what it turned down: the same words in the past are another message.
#[test]
fn a_picture_that_was_refused_takes_no_words_said_elsewhere() {
    let mut lab = Lab::new();
    lab.turn("Go.", "One.");
    lab.agy.refuses_pictures = true;
    let taken = lab.talk.send_as("x", "Look.", vec![image("img-1")]);
    taken.expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.is_written_beside("Look.", "Two.");
    let mut lab = lab.taken_up();
    let rows = lab.rows();
    let said = rows.iter().filter(|row| row.ends_with("> Look."));
    assert_eq!(said.count(), 1, "{rows:#?}");
}
