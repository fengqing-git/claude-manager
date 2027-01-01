//! News of a goal whose program broke off, before that is back: it waits with the daemon, and goes
//! in once. A turn that was cut off is gone on with first, and answers the person; what they write
//! meanwhile goes in at once, as ever.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use cm_model::Provider;
use serde_json::{Value, json};

use crate::again::{ASKED, CONTINUE, DONE, GOES_ON, PASSING, count, next_lead, times, told_again};
use crate::common::eventually;
use crate::late_tools::led_by;
use crate::lost::back_in;
use crate::support::{
    Crew, GOAL, Setup, WORK_CARD, answered, entered, failed_end, filled, filling, hello, pressed,
    read, send, settle, took, turn_end,
};

const NEXT: &str = "[Crew] Write the docs: done";
/// Longer than a test takes.
const MUCH_LATER: Duration = Duration::from_secs(60);

fn news(crew: &Crew, id: u64, text: &str) {
    crew.core.add_news(GOAL, id, text);
    crew.leads.news(GOAL);
}

/// The program asks something of the person: nothing goes into its box meanwhile.
fn card() -> Value {
    json!({
        "type": "permission", "id": "7", "tool": "Bash", "input": { "command": "make" },
        "suggestions": [], "origin": null,
    })
}

/// A goal in its first turn; it is looked at much later, and as late its lead would go on by
/// itself after a turn that was cut off.
async fn in_a_turn(provider: Provider) -> (Crew, ScriptedConversation) {
    let crew = Crew::start(Setup {
        provider,
        tick: MUCH_LATER,
        ..Setup::default()
    })
    .await;
    crew.boot(crew.work).await;
    crew.leads.time_again([MUCH_LATER; 3]);
    let (_, work) = crew.mid_turn(GOAL).await;
    (crew, work)
}

/// The program of `work` breaks off, and news comes.
async fn away_with_news(crew: &Crew, work: &ScriptedConversation) {
    work.broke_off();
    settle().await;
    news(crew, 41, DONE);
    settle().await;
}

/// `work`, which one message went into so far, is told to go on, and its turn answers the person.
/// The news goes in behind that, once.
async fn goes_on_then_hears(crew: &Crew, work: &ScriptedConversation) {
    let asked = count(work, DONE);
    pressed(work, 2).await;
    settle().await;
    assert_eq!(filled(work).last().unwrap().trim_end(), GOES_ON);
    assert_eq!((times(work), count(work, DONE)), (1, asked));
    assert!(crew.core.answered().is_empty(), "not answered yet");
    work.lines(answered("t2", GOES_ON, "Done."));
    pressed(work, 3).await;
    assert_eq!(crew.core.answered(), [GOAL]);
    let update = filled(work).pop().unwrap();
    work.lines(answered("t3", &update, "Merged it."));
    eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
    settle().await;
    assert_eq!((times(work), count(work, DONE)), (1, asked + 1));
    assert_eq!(crew.core.answered(), [GOAL], "told of once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_off_is_gone_on_with_before_news_from_meanwhile() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = in_a_turn(provider).await;
        away_with_news(&crew, &work).await;
        let _filling = filling(&work);
        work.lines(hello());
        goes_on_then_hears(&crew, &work).await;
        crew.stop().await;
    }
}

/// The news was given to the conversation before its program broke off, and nothing read it.
async fn goes_on_before_what_was_given_before(is_in_box: bool) {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = in_a_turn(provider).await;
        if !is_in_box {
            work.line(card());
            settle().await;
        }
        news(&crew, 41, DONE);
        settle().await;
        assert_eq!(count(&work, DONE), usize::from(is_in_box));
        work.broke_off();
        settle().await;
        let _filling = filling(&work);
        work.lines(hello());
        goes_on_then_hears(&crew, &work).await;
        crew.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_gone_on_with_before_news_that_waited_in_the_conversation() {
    goes_on_before_what_was_given_before(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_gone_on_with_before_news_that_was_in_the_box() {
    goes_on_before_what_was_given_before(true).await;
}

/// Without any it is told so a while after it is back, and at once as some comes.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_gone_on_with_before_news_from_right_after() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = in_a_turn(provider).await;
        work.broke_off();
        settle().await;
        let _filling = filling(&work);
        work.lines(hello());
        settle().await;
        assert_eq!(filled(&work).len(), 1, "it is not time yet");
        assert!(crew.goal(GOAL).goes_on_at.is_some());
        news(&crew, 41, DONE);
        goes_on_then_hears(&crew, &work).await;
        crew.stop().await;
    }
}

/// It breaks off again each time before a turn began on that word.
#[tokio::test(flavor = "multi_thread")]
async fn news_waits_behind_that_word_however_often_it_goes_in() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = in_a_turn(provider).await;
        away_with_news(&crew, &work).await;
        let _filling = filling(&work);
        for told in 1..=2 {
            work.lines(hello());
            pressed(&work, 1 + told).await;
            settle().await;
            assert_eq!((times(&work), count(&work, DONE)), (told, 0));
            work.broke_off();
            settle().await;
        }
        work.lines(hello());
        pressed(&work, 4).await;
        work.lines(answered("t2", GOES_ON, "Done."));
        pressed(&work, 5).await;
        settle().await;
        assert_eq!((times(&work), count(&work, DONE)), (3, 1));
        crew.stop().await;
    }
}

/// A turn had failed, and the time to go on comes while the program is away: the word waits in the
/// conversation then. Nothing else would have it said again.
#[tokio::test(flavor = "multi_thread")]
async fn that_word_stays_in_the_conversation_however_often_the_program_breaks_off() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = in_a_turn(provider).await;
        crew.leads.time_again([Duration::from_millis(600); 3]);
        work.line(failed_end("t1", PASSING));
        crew.until(GOAL, "about to go on", |goal| goal.goes_on_at.is_some())
            .await;
        work.broke_off();
        crew.until(GOAL, "told to go on", |goal| goal.goes_on_at.is_none())
            .await;
        for _ in 0..2 {
            settle().await;
            work.broke_off();
        }
        settle().await;
        assert_eq!(filled(&work).len(), 1, "it is not back yet");
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 2).await;
        settle().await;
        assert_eq!(filled(&work).last().unwrap().trim_end(), GOES_ON);
        assert_eq!(times(&work), 1);
        work.lines(answered("t2", GOES_ON, "Done."));
        eventually(|| async { crew.core.answered() == [GOAL] }).await;
        crew.stop().await;
    }
}

/// Their turn comes in the place of the one that was cut off, and answers all they said.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_writes_meanwhile_goes_in_first() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = in_a_turn(provider).await;
        away_with_news(&crew, &work).await;
        let chat = crew.goal(GOAL).chat.unwrap();
        send(&crew, &chat, "k1", ASKED).await;
        let _filling = filling(&work);
        work.lines(hello());
        pressed(&work, 2).await;
        assert_eq!(filled(&work)[1].trim_end(), ASKED);
        work.lines(took("t2", ASKED));
        pressed(&work, 3).await;
        work.line(turn_end("t2"));
        settle().await;
        let went_in = [ASKED, DONE, CONTINUE].map(|words| count(&work, words));
        assert_eq!(went_in, [1, 1, 0], "{:?}", filled(&work));
        assert_eq!(crew.core.answered(), [GOAL]);
        crew.stop().await;
    }
}

/// Neither goes in then, and the goal goes idle. Once they open it the news does, alone.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stopped_meanwhile_waits_for_them() {
    for provider in [Provider::Claude, Provider::Codex] {
        let crew = led_by(provider).await;
        let (_, work) = crew.mid_turn(GOAL).await;
        away_with_news(&crew, &work).await;
        crew.leads.interrupt(GOAL).await;
        work.lines(hello());
        crew.until_idle(GOAL).await;
        assert_eq!(filled(&work).len(), 1, "{:?}", filled(&work));
        assert_eq!(crew.core.news_left(GOAL), [41]);
        crew.leads.open(GOAL).await.unwrap();
        let goal = crew.until_on(GOAL, crew.work).await;
        let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
        let _filling = filling(&again);
        again.lines(hello());
        pressed(&again, 1).await;
        settle().await;
        assert_eq!((filled(&again).len(), count(&again, DONE)), (1, 1));
        crew.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_holds_both() {
    let (crew, work) = in_a_turn(Provider::Claude).await;
    away_with_news(&crew, &work).await;
    crew.core.set_paused(true);
    crew.leads.recheck();
    let _filling = filling(&work);
    work.lines(hello());
    settle().await;
    assert_eq!(filled(&work).len(), 1, "nothing goes in meanwhile");
    crew.core.set_paused(false);
    crew.leads.recheck();
    goes_on_then_hears(&crew, &work).await;
    crew.stop().await;
}

/// The card of its lead was held before the program was back.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_takes_over_goes_on_with_it_and_hears_the_news_once() {
    for provider in [Provider::Claude, Provider::Codex] {
        let crew = led_by(provider).await;
        let (goal, work) = crew.answered(GOAL).await;
        work.lines(took("t2", ASKED));
        settle().await;
        away_with_news(&crew, &work).await;
        // Another agent has none of the conversation, and is asked again.
        let words = match provider {
            Provider::Claude => CONTINUE,
            Provider::Codex | Provider::Antigravity => ASKED,
        };
        if provider == Provider::Claude {
            crew.record(goal.session.as_deref().unwrap());
        }
        crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
        crew.leads.recheck();
        settle().await;
        work.lines(hello());
        let next = next_lead(&crew, crew.personal).await;
        let asked = match provider {
            Provider::Claude => entered(&next, words).await,
            Provider::Codex | Provider::Antigravity => told_again(&next, words).await,
        };
        next.lines(answered("t3", &asked, "Half way."));
        let update = entered(&next, DONE).await;
        next.lines(answered("t4", &update, "Merged it."));
        eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
        settle().await;
        let went_in = filled(&next);
        let at = |words: &str| went_in.iter().position(|text| text.contains(words));
        assert!(at(words) < at(DONE), "{went_in:?}");
        assert_eq!((count(&work, DONE), count(&next, DONE)), (0, 1));
        assert_eq!(crew.core.answered(), [GOAL; 2]);
        crew.stop().await;
    }
}

/// Its server went on without the program: with the turn, or until that was over.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_codex_went_on_with_is_not_gone_on_with_again() {
    for is_over in [false, true] {
        let (crew, work) = in_a_turn(Provider::Codex).await;
        away_with_news(&crew, &work).await;
        let _filling = filling(&work);
        let mut lines = back_in("t1");
        if is_over {
            lines.push(turn_end("t1"));
        }
        work.lines(lines);
        pressed(&work, 2).await;
        if !is_over {
            assert!(crew.core.answered().is_empty(), "not answered yet");
            work.line(turn_end("t1"));
        }
        settle().await;
        assert_eq!((times(&work), count(&work, DONE)), (0, 1));
        assert_eq!(crew.core.answered(), [GOAL]);
        crew.stop().await;
    }
}

/// Each time it waited in the conversation and came back out, which does not count as told.
#[tokio::test(flavor = "multi_thread")]
async fn news_is_not_held_up_however_often_the_program_breaks_off() {
    for provider in [Provider::Claude, Provider::Codex] {
        // Looked at often, the goal gives it to the conversation in each of the turns.
        let crew = led_by(provider).await;
        crew.leads.time_again([MUCH_LATER; 3]);
        let (_, work) = crew.mid_turn(GOAL).await;
        work.line(card());
        settle().await;
        news(&crew, 41, DONE);
        settle().await;
        let _filling = filling(&work);
        for turn in 2..=4 {
            work.broke_off();
            settle().await;
            work.lines(hello());
            pressed(&work, turn).await;
            let mut lines = took(&format!("t{turn}"), GOES_ON);
            lines.push(card());
            work.lines(lines);
            settle().await;
        }
        assert_eq!((times(&work), count(&work, DONE)), (3, 0));
        work.line(json!({ "type": "permission_cancel", "id": "7", "reason": "aborted" }));
        pressed(&work, 5).await;
        let update = filled(&work).pop().unwrap();
        work.lines([read(&update), turn_end("t4")]);
        eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
        news(&crew, 42, NEXT);
        pressed(&work, 6).await;
        assert_eq!((count(&work, DONE), count(&work, NEXT)), (1, 1));
        crew.stop().await;
    }
}
