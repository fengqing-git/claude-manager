//! What is no copy for another account takes nothing along (docs/cross-account.md): a question
//! nobody answered, a branch the person makes, a fork, a crew's conversation, and a session that
//! Linux does not say is the copy.

use std::time::Duration;

use cm_daemon::testing::ProbeLaunch;
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::account_copy_desk::{
    CLOSED, COPY, DESK, Desk, MADE_TITLE, OPEN, OWN_TITLE, Open, turn_start,
};
use crate::account_switch::{PROMPT, recorded_question};
use crate::served::eventually;
use crate::support::{file_until, hello};

/// Longer than Linux is first waited for, and asked again after.
const QUIET: Duration = Duration::from_millis(2500);

/// All but the sub-sessions that are open is where it was, and `session` is called and placed as
/// Claude Code says.
async fn stays_with_the_desk(desk: &Desk, session: &str) {
    let original = desk.listed(DESK).await;
    assert_eq!(original.title.as_deref(), Some(OWN_TITLE));
    assert!(desk.children(DESK).await.contains(&CLOSED.to_owned()));
    assert_eq!(desk.pinned().await, [DESK]);
    assert!(
        desk.labels()
            .await
            .iter()
            .all(|label| label.session == DESK)
    );

    let other = desk.listed(session).await;
    assert_eq!(other.title.as_deref(), Some(MADE_TITLE));
    assert!(!desk.children(session).await.contains(&CLOSED.to_owned()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn left_at_the_question_all_stays_and_the_copy_may_come_later() {
    let mut desk = Desk::start().await;
    desk.open_asked(DESK).await;
    let mut desk = desk.restart().await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [DESK]);

    // Copied then, and closed again before Claude Code said a word of it, it asks once more.
    let chat = desk.open_asked(DESK).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.answered_whose(&chat);
    let mut desk = desk.restart().await;
    stays_with_the_desk(&desk, COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);

    let chat = desk.open_asked(DESK).await;
    desk.goes_on(&chat, DESK, COPY).await;
    assert_eq!(desk.children(COPY).await, [OPEN, CLOSED]);
    assert_eq!(desk.pinned().await, [COPY]);
    desk.stop().await;
}

/// Linux says what it never would: that the branch were the copy for another account.
async fn branches(desk: &Desk, chat: &Open, is_told: bool) {
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy(DESK, COPY);
    desk.is_in_copy(DESK, COPY);
    if is_told {
        let ran = json!({"kind": "command_output", "name": "branch", "args": "",
            "text": "Branched"});
        desk.says(chat, [ran]);
    }
    desk.turn(chat, COPY, "Try it otherwise", "On it.");
    desk.until_in(chat, COPY).await;
}

/// Those that are open go with the terminal, as with `/clear`: somebody is to hear them. The rest
/// is the original's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_branch_leaves_all_but_the_open_sub_sessions_with_the_original() {
    // Nothing of another account is looked for once the person made a branch, nor once a turn
    // began in the original.
    for is_begun in [false, true] {
        let mut desk = Desk::start().await;
        desk.open(OPEN).await;
        let chat = desk.open(DESK).await;
        if is_begun {
            desk.turn(&chat, DESK, "How are we doing?", "Well.");
        }
        branches(&desk, &chat, !is_begun).await;
        tokio::time::sleep(QUIET).await;
        stays_with_the_desk(&desk, COPY).await;
        assert_eq!(desk.children(DESK).await, [CLOSED], "begun: {is_begun}");
        assert_eq!(desk.children(COPY).await, [OPEN], "begun: {is_begun}");
        assert!(desk.notes_of(&chat, COPY).is_empty());

        let desk = desk.restart().await;
        stays_with_the_desk(&desk, COPY).await;
        desk.stop().await;
    }
}

/// One started as a fork is another conversation from the start, whoever makes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_takes_nothing_along() {
    let mut desk = Desk::start().await;
    let fork = desk.take_up(DESK, true).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy(DESK, COPY);
    desk.is_in_copy(DESK, COPY);
    desk.served.run.say(&fork.host, &[hello(COPY)]);
    desk.turn(&fork, COPY, "Try it otherwise", "On it.");
    desk.until_in(&fork, COPY).await;
    tokio::time::sleep(QUIET).await;
    stays_with_the_desk(&desk, COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert!(desk.notes_of(&fork, COPY).is_empty());
    desk.stop().await;
}

/// Linux cannot say, or says no: the conversation goes on under its new id as after `/clear`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_that_linux_does_not_call_the_copy_takes_nothing_along() {
    let mut desk = Desk::start().await;
    let chat = desk.open_asked(DESK).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.answered_whose(&chat);
    desk.says(&chat, [turn_start("t1", COPY)]);
    desk.until_in(&chat, COPY).await;
    tokio::time::sleep(QUIET).await;
    stays_with_the_desk(&desk, COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    assert!(desk.kept(&chat).get("copied").is_none());
    desk.stop().await;
}

/// A crew's conversation is its goal's or its task's, and its own rules say where it goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crews_conversation_is_left_to_the_crew() {
    let desk = Desk::start().await;
    let run = &desk.served.run;
    let host = run.host().await;
    let probe = run
        .chat_with(&host.id, ProbeLaunch::Resume(DESK.into()), |setup| {
            setup.lead = Some(Duration::from_secs(90));
        })
        .await;
    file_until(&run.ctl_file("claude-1.args"), |args| !args.is_empty()).await;
    desk.record_copy(DESK, COPY, &desk.project);
    desk.is_copy(DESK, COPY);
    desk.is_in_copy(DESK, COPY);
    run.screen(1, "a-question", &recorded_question());
    eventually(|| async { probe.status().asks_whose }).await;
    run.screen(1, "b-answered", PROMPT);
    eventually(|| async { !probe.status().asks_whose }).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(probe.status().chat.session, DESK);
    stays_with_the_desk(&desk, COPY).await;
    assert_eq!(desk.children(DESK).await, [OPEN, CLOSED]);
    desk.stop().await;
}
