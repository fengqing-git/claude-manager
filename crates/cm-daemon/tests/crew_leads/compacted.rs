//! After a compaction the first words that come in are answered, news and the person's alike: what
//! is open follows once Claude answers. A turn that Claude Code cuts short by itself, for a message
//! right behind the one it began with, is no stop: the next turn answers both, and the goal goes on.

use cm_daemon::testing::ScriptedConversation;
use serde_json::{Value, json};

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, Setup, answered, entered, event, filled, read, said, send, settle, took, turn_end,
    user,
};

const DONE: &str = "[Crew] Fix the redirect: done";
const NEXT: &str = "[Crew] Write the docs: done";
const ITEMS: &str = "- Fix the redirect (t4k2az): waits for its merge";
const TOLD: &str = "What is open in this goal now";
const WORDS: &str = "Where are we?";

fn news(crew: &Crew, id: u64, text: &str) {
    crew.core.add_news(GOAL, id, text);
    crew.leads.news(GOAL);
}

fn times(work: &ScriptedConversation, text: &str) -> usize {
    let filled = filled(work).into_iter();
    filled.filter(|filled| filled.contains(text)).count()
}

fn cut(turn: &str) -> Value {
    event(
        json!({ "kind": "turn_end", "turn": turn, "reason": "aborted", "detail": "", "isCut": true }),
    )
}

/// A goal whose Claude Code compacted its conversation once its first turn was over.
async fn compacted(crew: &Crew) -> ScriptedConversation {
    crew.core.set_open_items(ITEMS);
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    for is_on in [true, false] {
        work.line(event(json!({ "kind": "compact", "isOn": is_on })));
        settle().await;
    }
    assert_eq!(times(&work, TOLD), 0, "nothing wakes it");
    work
}

/// Whoever wrote them, and whether Claude's own come right away or a while later.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_open_follows_the_first_words_once_claude_answers() {
    for (is_persons, is_quick) in [(false, false), (false, true), (true, false), (true, true)] {
        let crew = Crew::start(Setup::default()).await;
        let work = compacted(&crew).await;
        let first = if is_persons {
            let chat = crew.goal(GOAL).chat.unwrap();
            send(&crew, &chat, "k1", WORDS).await;
            WORDS
        } else {
            news(&crew, 41, DONE);
            DONE
        };
        let entered_first = entered(&work, first).await;
        work.lines(took("t2", entered_first.trim()));
        if !is_quick {
            settle().await;
            assert_eq!(times(&work, TOLD), 0, "not right behind it");
        }
        work.line(said("t2", "Looking."));
        let open = entered(&work, TOLD).await;
        assert!(open.contains(ITEMS), "{open}");
        work.lines([user(open.trim()), read(open.trim()), turn_end("t2")]);
        settle().await;
        work.lines(answered("t3", "[Crew] more", "Yes."));
        settle().await;
        assert_eq!((times(&work, first), times(&work, TOLD)), (1, 1));
        crew.stop().await;
    }
}

/// The news, and the person's words right behind it. Mostly these are said to be read before the
/// turn is said to be over.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_claude_code_cut_short_stops_no_goal() {
    for is_read_first in [true, false] {
        let crew = Crew::start(Setup::default()).await;
        let work = compacted(&crew).await;
        let chat = crew.goal(GOAL).chat.unwrap();
        news(&crew, 41, DONE);
        let first = entered(&work, DONE).await;
        work.lines(took("t2", first.trim()));
        send(&crew, &chat, "k1", WORDS).await;
        entered(&work, WORDS).await;
        work.line(user(WORDS));
        work.lines(if is_read_first {
            [read(WORDS), cut("t2")]
        } else {
            [cut("t2"), read(WORDS)]
        });
        settle().await;
        assert!(!crew.goal(GOAL).news_waits, "nobody stopped it");
        work.lines([
            event(json!({ "kind": "turn_start", "turn": "t3" })),
            said("t3", "Both seen."),
            turn_end("t3"),
        ]);
        eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
        // The next news goes in by itself.
        news(&crew, 42, NEXT);
        entered(&work, NEXT).await;
        assert!(!crew.goal(GOAL).news_waits);
        assert_eq!((times(&work, DONE), times(&work, WORDS)), (1, 1));
        assert!(work.sent("abort").is_empty());
        crew.stop().await;
    }
}
