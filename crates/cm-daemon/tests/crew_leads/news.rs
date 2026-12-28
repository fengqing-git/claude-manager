//! News of a goal's tasks goes in at once, also in the middle of a turn, counts as told once
//! Claude Code took it, and wakes a goal that went idle.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use serde_json::json;

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, IDLE, LIMIT, Setup, answered, entered, event, failed_end, filled, filled_with,
    hello, read, settle, took, turn_end, user,
};

const DONE: &str = "[Crew] Fix the redirect: done";
const ASKED: &str = "[Crew] Fix the tests: asks which browser";

fn tell(crew: &Crew, id: u64, text: &str) {
    crew.core.add_news(GOAL, id, text);
    crew.leads.news(GOAL);
}

fn times(conversation: &ScriptedConversation, text: &str) -> usize {
    filled(conversation)
        .iter()
        .filter(|filled| filled.contains(text))
        .count()
}

async fn until_told(crew: &Crew) {
    eventually(|| async { crew.core.news_left(GOAL).is_empty() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_goes_in_at_once_between_turns() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    tell(&crew, 41, &format!("{DONE}. See @/etc/hosts"));
    let update = entered(&work, DONE).await;
    assert!(
        update.contains("See ＠/etc/hosts") && !update.contains('@'),
        "a member's words attach no file: {update}"
    );
    work.lines(answered("t2", &update, "Merged it."));
    until_told(&crew).await;
    assert_eq!(times(&work, DONE), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_goes_in_during_a_turn_and_counts_once_claude_code_read_it() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    tell(&crew, 41, DONE);
    let update = entered(&work, DONE).await;
    // What comes while it is on its way goes next, not with it again.
    tell(&crew, 42, ASKED);
    settle().await;
    assert_eq!(
        crew.core.news_left(GOAL),
        [41, 42],
        "in Claude Code's box, not read yet"
    );
    assert_eq!(times(&work, ASKED), 0);
    work.line(user(&update));
    settle().await;
    assert_eq!(
        crew.core.news_left(GOAL),
        [41, 42],
        "its submission is not its reading"
    );
    work.line(read(&update));
    eventually(|| async { crew.core.news_left(GOAL) == [42] }).await;
    let next = entered(&work, ASKED).await;
    assert!(!next.contains(DONE), "only what is new: {next}");
    work.lines([user(&next), read(&next)]);
    until_told(&crew).await;
    assert!(!work.is_closed(), "the turn goes on");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_the_next_turn_began_with_counts_as_told() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    tell(&crew, 41, DONE);
    entered(&work, DONE).await;
    settle().await;
    assert_eq!(crew.core.news_left(GOAL), [41]);
    work.line(turn_end("t1"));
    settle().await;
    assert_eq!(crew.core.news_left(GOAL), [41], "nobody read it yet");
    work.line(event(json!({ "kind": "turn_start", "turn": "t2" })));
    work.line(read(DONE));
    until_told(&crew).await;
    settle().await;
    assert_eq!(times(&work, DONE), 1, "told once");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_a_limit_cut_short_goes_to_the_next_lead() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    tell(&crew, 41, DONE);
    entered(&work, DONE).await;
    work.line(failed_end("t1", LIMIT));
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(crew.core.news_left(GOAL), [41], "never read");
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let line = entered(&personal, "[Pilot handed over from").await;
    personal.lines(took("t2", &line));
    let update = entered(&personal, DONE).await;
    personal.lines([user(&update), read(&update)]);
    until_told(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_counts_as_told_only_once_claude_code_took_it() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    tell(&crew, 51, DONE);
    filled_with(&work, DONE).await;
    work.account_stopping();
    crew.until_idle(GOAL).await;
    assert_eq!(
        crew.core.news_left(GOAL),
        [51],
        "it never went in, so it waits"
    );
    settle().await;
    assert!(
        crew.goal(GOAL).chat.is_none(),
        "and does not start the account someone stopped again"
    );
    crew.boot(crew.work).await;
    let woken = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(woken.chat.as_ref().unwrap()).await;
    again.lines(hello());
    let update = entered(&again, DONE).await;
    again.lines(answered("t2", &update, "Merged it."));
    until_told(&crew).await;
    crew.stop().await;
}

/// Such as where a hook of the person's keeps the turn from beginning.
#[tokio::test(flavor = "multi_thread")]
async fn news_the_conversation_shows_holds_up_no_other_though_no_turn_begins() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    tell(&crew, 41, DONE);
    let update = entered(&work, DONE).await;
    work.line(user(&update));
    settle().await;
    assert_eq!(crew.core.news_left(GOAL), [41], "a turn may begin yet");
    work.line(event(
        json!({ "kind": "notice", "code": "submit_failed", "detail": "no" }),
    ));
    until_told(&crew).await;
    tell(&crew, 42, ASKED);
    entered(&work, ASKED).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn news_wakes_an_idle_goal_on_its_lead() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let chat = goal.chat.unwrap();
    crew.until_idle(GOAL).await;
    assert!(work.is_closed(), "idle for {IDLE:?}: its Claude Code ended");
    tell(&crew, 43, ASKED);
    let woken = crew.until(GOAL, "woken", |goal| goal.chat.is_some()).await;
    assert_eq!(woken.chat.as_ref(), Some(&chat), "same lead, same session");
    let again = crew.conversation(&chat).await;
    assert_eq!(again.started_with()["isResumed"], true);
    again.lines(cm_daemon::testing::ready_and_hello());
    let update = entered(&again, ASKED).await;
    again.lines(answered("t2", &update, "Safari."));
    until_told(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archived_goal_is_not_woken() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    crew.until_idle(GOAL).await;
    tell(&crew, 43, ASKED);
    settle().await;
    assert!(crew.goal(GOAL).chat.is_none());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_news_does_not_go_in_again_and_again() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    // A core that says the same news waits whatever it is told.
    for count in 1..=3 {
        tell(&crew, 41, DONE);
        eventually(|| async { times(&work, DONE) == count }).await;
        let latest = work.sent("fill_prompt").pop().unwrap();
        work.line(event(json!({
            "kind": "prompt_filled", "requestId": latest["requestId"], "isFilled": true,
            "refusal": null,
        })));
        settle().await;
        work.lines(answered(&format!("n{count}"), DONE, "Seen."));
        until_told(&crew).await;
    }
    tell(&crew, 41, DONE);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(times(&work, DONE), 3);
    // The person speaks: it may go in again.
    work.lines(answered("t9", "Anything new?", "No."));
    crew.leads.news(GOAL);
    eventually(|| async { times(&work, DONE) == 4 }).await;
    crew.stop().await;
}
