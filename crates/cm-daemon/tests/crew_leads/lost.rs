//! What went into a goal's conversation whose program broke off before a turn began on it, or
//! before the turn under way read it: once the program is back it goes in again, and once more is
//! enough. The word to go on with the turn that was cut off comes first. Codex's server may have
//! read it all the same, which it says.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use cm_model::Provider;
use serde_json::{Value, json};

use crate::again::{ASKED, DONE, GOES_ON, count, times};
use crate::broke_off::woken;
use crate::common::eventually;
use crate::late_tools::led_by;
use crate::support::{
    Crew, GOAL, Setup, answered, entered, event, filled, filling, hello, pressed, read, send,
    settle, took, turn_end, user,
};

const FIRST: &str = "Fix the login page";
const NEXT: &str = "[Crew] Fix the sign-up page: done";
const SOON: Duration = Duration::from_millis(50);
/// Longer than a test takes.
const MUCH_LATER: Duration = Duration::from_secs(60);

/// News goes in, and the conversation shows it or not yet.
async fn is_given_news(crew: &Crew, work: &ScriptedConversation, is_shown: bool) -> String {
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(work, DONE).await;
    if is_shown {
        work.line(user(&update));
    }
    settle().await;
    update
}

/// The same, and its program breaks off.
async fn loses_news(crew: &Crew, work: &ScriptedConversation, is_shown: bool) -> String {
    let update = is_given_news(crew, work, is_shown).await;
    work.broke_off();
    settle().await;
    assert_eq!(crew.core.news_left(GOAL), [41], "nobody read it");
    update
}

async fn until_told(crew: &Crew) {
    eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
}

fn begins(turn: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": turn }))
}

/// It is back, and its server is in `turn`.
pub fn back_in(turn: &str) -> Vec<Value> {
    let mut lines = hello();
    lines.push(begins(turn));
    lines
}

/// It counts as told once a turn began on it.
#[tokio::test(flavor = "multi_thread")]
async fn news_no_turn_began_on_goes_in_again() {
    for (provider, is_shown) in [
        (Provider::Claude, false),
        (Provider::Claude, true),
        (Provider::Codex, true),
    ] {
        let crew = led_by(provider).await;
        let (_, work) = crew.answered(GOAL).await;
        settle().await;
        let update = loses_news(&crew, &work, is_shown).await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 3).await;
        assert_eq!(count(&work, DONE), 2);
        assert_eq!(crew.core.news_left(GOAL), [41], "not read yet");
        work.lines(answered("t2", &update, "Merged it."));
        until_told(&crew).await;
        settle().await;
        assert_eq!(count(&work, DONE), 2, "once more is enough");
        crew.stop().await;
    }
}

/// As while the terminal shows Claude Code's transcript: it says nothing of that Enter, and the
/// words stand in the box.
#[tokio::test(flavor = "multi_thread")]
async fn news_whose_enter_did_nothing_is_entered_again_and_the_next_follows() {
    let crew = led_by(Provider::Claude).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    let update = is_given_news(&crew, &work, false).await;
    crew.core.add_news(GOAL, 42, NEXT);
    crew.leads.news(GOAL);
    settle().await;
    let _filling = filling(&work);
    pressed(&work, 3).await;
    assert_eq!(crew.core.news_left(GOAL), [41, 42], "nobody read it");
    assert_eq!(count(&work, NEXT), 0, "one at a time");
    work.lines(answered("t2", &update, "Merged it."));
    pressed(&work, 4).await;
    assert_eq!(count(&work, NEXT), 1);
    assert_eq!(crew.core.news_left(GOAL), [42]);
    work.lines(answered("t3", NEXT, "And that."));
    until_told(&crew).await;
    crew.stop().await;
}

/// Which answers the person, as the turn would have.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_off_is_gone_on_with_before_the_news_lost_with_it() {
    for provider in [Provider::Claude, Provider::Codex] {
        let crew = led_by(provider).await;
        let (_, work) = crew.mid_turn(GOAL).await;
        loses_news(&crew, &work, true).await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 3).await;
        assert_eq!((times(&work), count(&work, DONE)), (1, 1));
        assert!(crew.core.answered().is_empty(), "not answered yet");
        work.lines(answered("t2", GOES_ON, "Done."));
        pressed(&work, 4).await;
        assert_eq!((times(&work), count(&work, DONE)), (1, 2));
        assert_eq!(crew.core.answered(), [GOAL]);
        crew.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn that_word_comes_first_after_a_pause_too() {
    let crew = led_by(Provider::Claude).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    loses_news(&crew, &work, true).await;
    crew.core.set_paused(true);
    crew.leads.recheck();
    let _filling = filling(&work);
    work.lines(hello());
    settle().await;
    assert_eq!(filled(&work).len(), 2, "nothing goes in meanwhile");
    crew.core.set_paused(false);
    crew.leads.recheck();
    pressed(&work, 3).await;
    assert_eq!((times(&work), count(&work, DONE)), (1, 1));
    crew.stop().await;
}

/// It breaks off once more before a turn began on that word.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_to_go_on_goes_in_again_too() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = woken(provider).await;
        let _filling = filling(&work);
        for told in 1..=2 {
            work.broke_off();
            settle().await;
            work.lines(hello());
            pressed(&work, 2 + told).await;
            assert_eq!(times(&work), told);
        }
        work.lines(answered("t3", GOES_ON, "Done."));
        settle().await;
        assert_eq!((times(&work), count(&work, DONE)), (2, 1));
        crew.stop().await;
    }
}

/// What the person writes meanwhile goes in first, and its turn counts for no news.
#[tokio::test(flavor = "multi_thread")]
async fn lost_news_goes_in_behind_the_persons_words() {
    for provider in [Provider::Claude, Provider::Codex] {
        let crew = led_by(provider).await;
        let (goal, work) = crew.answered(GOAL).await;
        settle().await;
        loses_news(&crew, &work, true).await;
        send(&crew, goal.chat.as_ref().unwrap(), "k1", ASKED).await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 3).await;
        work.lines(took("t2", ASKED));
        pressed(&work, 4).await;
        settle().await;
        assert_eq!((count(&work, ASKED), count(&work, DONE)), (1, 2));
        assert_eq!(crew.core.news_left(GOAL), [41], "not read yet");
        crew.stop().await;
    }
}

/// It waited in the conversation all along, and is not lost.
#[tokio::test(flavor = "multi_thread")]
async fn news_from_while_the_program_was_away_goes_in_once() {
    for provider in [Provider::Claude, Provider::Codex] {
        let crew = led_by(provider).await;
        let (_, work) = crew.answered(GOAL).await;
        settle().await;
        work.broke_off();
        settle().await;
        crew.core.add_news(GOAL, 41, DONE);
        crew.leads.news(GOAL);
        settle().await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 2).await;
        settle().await;
        assert_eq!(count(&work, DONE), 1);
        assert_eq!(crew.core.news_left(GOAL), [41], "not read yet");
        crew.stop().await;
    }
}

/// Its server goes on without the program: in a turn, or in one that is over by now.
#[tokio::test(flavor = "multi_thread")]
async fn news_codex_has_on_record_does_not_go_in_again() {
    for back in [back_in("t2"), hello()] {
        let crew = led_by(Provider::Codex).await;
        let (_, work) = crew.answered(GOAL).await;
        settle().await;
        is_given_news(&crew, &work, true).await;
        work.broke_off_on_record();
        settle().await;
        assert_eq!(crew.core.news_left(GOAL), [41], "nobody knows yet");
        let _filling = filling(&work);
        work.lines(back);
        until_told(&crew).await;
        settle().await;
        assert_eq!(count(&work, DONE), 1);
        crew.stop().await;
    }
}

/// The turn may read it yet, until it is over.
#[tokio::test(flavor = "multi_thread")]
async fn news_the_turn_codex_goes_on_with_did_not_read_goes_in_behind_it() {
    let crew = led_by(Provider::Codex).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    let update = loses_news(&crew, &work, true).await;
    let _filling = filling(&work);
    work.lines(back_in("t1"));
    settle().await;
    settle().await;
    assert_eq!(count(&work, DONE), 1);
    assert_eq!(crew.core.news_left(GOAL), [41], "not read yet");
    work.line(turn_end("t1"));
    pressed(&work, 3).await;
    assert_eq!((times(&work), count(&work, DONE)), (0, 2));
    work.lines(answered("t2", &update, "Merged it."));
    until_told(&crew).await;
    crew.stop().await;
}

/// They are kept for the goal until a turn began on them.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_sent_to_the_goal_goes_in_again() {
    for is_shown in [false, true] {
        let crew = led_by(Provider::Claude).await;
        let (_, work) = crew.answered(GOAL).await;
        settle().await;
        crew.leads.say(GOAL, "k1", ASKED).await.unwrap();
        let words = entered(&work, ASKED).await;
        if is_shown {
            work.line(user(&words));
        }
        settle().await;
        work.broke_off();
        settle().await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 3).await;
        assert_eq!(count(&work, ASKED), 2);
        work.lines(answered("t2", &words, "Nearly."));
        settle().await;
        assert_eq!(count(&work, ASKED), 2, "once more is enough");
        crew.stop().await;
    }
}

/// Nothing else has them: neither the daemon nor, before a turn began, Claude Code's record.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_typed_in_the_conversation_goes_in_again() {
    for is_shown in [false, true] {
        let crew = led_by(Provider::Claude).await;
        let (goal, work) = crew.answered(GOAL).await;
        settle().await;
        send(&crew, goal.chat.as_ref().unwrap(), "k1", ASKED).await;
        let words = entered(&work, ASKED).await;
        if is_shown {
            work.line(user(&words));
        }
        settle().await;
        work.broke_off();
        settle().await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 3).await;
        assert_eq!(count(&work, ASKED), 2, "shown: {is_shown}");
        work.lines(answered("t2", &words, "Nearly."));
        settle().await;
        assert_eq!(count(&work, ASKED), 2, "once more is enough");
        crew.stop().await;
    }
}

/// The goal begins with it: no news comes before.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_message_goes_in_again_before_any_news() {
    let crew = led_by(Provider::Claude).await;
    let (_, work) = crew.running(GOAL).await;
    settle().await;
    work.broke_off();
    settle().await;
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let _filling = filling(&work);
    work.lines(hello());
    pressed(&work, 2).await;
    settle().await;
    assert_eq!((count(&work, FIRST), count(&work, DONE)), (2, 0));
    work.lines(answered("t1", FIRST, "On it."));
    pressed(&work, 3).await;
    assert_eq!((count(&work, FIRST), count(&work, DONE)), (2, 1));
    crew.stop().await;
}

/// Such as where a hook of theirs keeps the turn from beginning.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_words_are_let_go_of_though_no_turn_comes_of_them() {
    let crew = led_by(Provider::Claude).await;
    let (goal, work) = crew.answered(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    settle().await;
    crew.leads.say(GOAL, "k1", ASKED).await.unwrap();
    let words = entered(&work, ASKED).await;
    work.line(user(&words));
    settle().await;
    work.line(event(
        json!({ "kind": "notice", "code": "submit_failed", "detail": "no" }),
    ));
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let goal = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    crew.until_running(GOAL).await;
    settle().await;
    assert_eq!(count(&again, ASKED), 0, "{:?}", filled(&again));
    crew.stop().await;
}

/// Claude Code cuts a turn short by itself for what comes right behind the words it began with,
/// and tells no end of it: the next one answers both. The news counts by then, however long until
/// the goal is looked at, and is not lost should the program break off in that turn.
#[tokio::test(flavor = "multi_thread")]
async fn news_a_turn_was_cut_short_for_counts_as_the_next_begins() {
    for is_read_first in [true, false] {
        let crew = Crew::start(Setup {
            tick: MUCH_LATER,
            ..Setup::default()
        })
        .await;
        crew.boot(crew.work).await;
        crew.leads.time_again([SOON; 3]);
        let (_, work) = crew.answered(GOAL).await;
        settle().await;
        work.lines(took("t2", ASKED));
        settle().await;
        let update = is_given_news(&crew, &work, true).await;
        assert_eq!(crew.core.news_left(GOAL), [41], "not read yet");
        let cut = event(json!({
            "kind": "turn_end", "turn": "t2", "reason": "aborted", "detail": "", "isCut": true,
        }));
        let mut told = [read(&update), cut];
        if !is_read_first {
            told.reverse();
        }
        for line in told {
            work.line(line);
        }
        settle().await;
        work.line(begins("t3"));
        until_told(&crew).await;

        work.broke_off();
        settle().await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 3).await;
        work.lines(answered("t4", GOES_ON, "Done."));
        settle().await;
        settle().await;
        assert_eq!((times(&work), count(&work, DONE)), (1, 1));
        crew.stop().await;
    }
}
